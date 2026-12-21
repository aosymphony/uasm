//! The event log: every change of an asset is an event, and nothing in
//! the log is ever edited or deleted.
//!
//! The log lives in its own column family (`uasm.events`) in the same
//! kv as the assets.
//! The key is the asset id followed by the event's sequence number
//! (u64, big-endian), so one asset's events read back in order.
//! The store offers append and read; it has no call that changes or
//! removes an event.
//! An asset that is merged into another or deleted keeps its events.

use chrono::{DateTime, Utc};
use fndn_kv_stor_prs::ScanRange;
use ifas_entity::{AssetId, AssetResult};
use serde::{Deserialize, Serialize};

use crate::{backend, AsumStore};

/// One event of an asset's life.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetEvent {
    /// 1, 2, 3 … per asset.
    pub seq: u64,
    /// When it happened.
    pub at: DateTime<Utc>,
    /// The family that wrote it (`aspm`, `disc`, `asim`, `asum` …).
    pub family: String,
    /// What happened (`created`, `facet-set`, `merged`, `acquired` …).
    pub what: String,
    /// The event's own fields.
    #[serde(default)]
    pub data: serde_json::Value,
}

fn key(id: &AssetId, seq: u64) -> Vec<u8> {
    let mut k = id.0.to_vec();
    k.extend_from_slice(&seq.to_be_bytes());
    k
}

impl AsumStore {
    /// Append an event to `id`'s log, now, in the name of the store's
    /// writer family (see [`AsumStore::set_family`]).
    pub fn append_event(&self, id: &AssetId, what: &str, data: serde_json::Value) -> AssetResult<AssetEvent> {
        let family = self.writer.lock().family.clone();
        self.append_event_as(id, &family, what, Utc::now(), data)
    }

    /// Append an event with its own family and time (a migration copies
    /// a register's history with the dates it was recorded on). The
    /// store's actor, when set, is added to the data as `by`.
    pub fn append_event_as(
        &self,
        id: &AssetId,
        family: &str,
        what: &str,
        at: DateTime<Utc>,
        mut data: serde_json::Value,
    ) -> AssetResult<AssetEvent> {
        if let Some(by) = self.writer.lock().by.clone() {
            if data.is_null() {
                data = serde_json::json!({});
            }
            if let Some(o) = data.as_object_mut() {
                o.entry("by").or_insert(serde_json::Value::String(by));
            }
        }
        let seq = self.events(id)?.last().map(|e| e.seq).unwrap_or(0) + 1;
        let ev = AssetEvent { seq, at, family: family.to_string(), what: what.to_string(), data };
        let bytes = serde_json::to_vec(&ev).map_err(backend)?;
        self.wait(self.kv.put(&self.events, &key(id, seq), &bytes)).map_err(backend)?;
        Ok(ev)
    }

    /// `id`'s own events, oldest first.
    pub fn events(&self, id: &AssetId) -> AssetResult<Vec<AssetEvent>> {
        let rows = self
            .wait(self.kv.scan(&self.events, ScanRange::prefix(id.0.to_vec())))
            .map_err(backend)?;
        // an event names the family that wrote it as it was called then: it is read as the family's name of today
        // (the log itself is never edited)
        rows.iter()
            .map(|(_, v)| {
                serde_json::from_slice::<AssetEvent>(v).map_err(backend).map(|mut e| {
                    let now = crate::renamed_families::current(&e.family);
                    if now != e.family {
                        e.family = now.to_string();
                    }
                    e
                })
            })
            .collect()
    }

    /// The whole history of `id`: its own events and those of every asset
    /// merged into it (followed through their `merged` events), by time.
    /// Each event is returned with the asset it was written on.
    pub fn history(&self, id: &AssetId) -> AssetResult<Vec<(AssetId, AssetEvent)>> {
        let mut out = Vec::new();
        let mut todo = vec![*id];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(cur) = todo.pop() {
            if !seen.insert(cur) {
                continue;
            }
            for e in self.events(&cur)? {
                if e.what == "merged" {
                    if let Some(hex) = e.data.get("absorbed").and_then(|v| v.as_str()) {
                        if let Some(abs) = parse_hex_id(hex) {
                            todo.push(abs);
                        }
                    }
                }
                out.push((cur, e));
            }
        }
        out.sort_by(|a, b| a.1.at.cmp(&b.1.at).then(a.1.seq.cmp(&b.1.seq)));
        Ok(out)
    }

    /// Every event in the store (all assets), in key order.
    pub fn event_count(&self) -> AssetResult<usize> {
        Ok(self.wait(self.kv.scan(&self.events, ScanRange::all())).map_err(backend)?.len())
    }
}

/// An `AssetId` from its 64-digit hex form.
pub fn parse_hex_id(hex: &str) -> Option<AssetId> {
    let h = hex.trim();
    if h.len() != 64 {
        return None;
    }
    let mut b = [0u8; 32];
    for (i, slot) in b.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(AssetId(b))
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;

    #[test]
    fn events_append_in_order_and_are_never_rewritten() {
        let s = store();
        let a = host("p.example.com", "p");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.set_actor("ann");
        let e2 = s.append_event(&id, "moved", serde_json::json!({ "to": "hall 2" })).unwrap();
        let e3 = s.append_event(&id, "moved", serde_json::json!({ "to": "hall 3" })).unwrap();
        assert_eq!((e2.seq, e3.seq), (2, 3));
        assert_eq!(e2.data["by"], "ann", "the actor is named");
        let all = s.events(&id).unwrap();
        assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(all[1], e2, "an earlier event is unchanged by a later append");
        // re-ingesting the asset adds no event and changes none
        s.put_asset(host("p.example.com", "p")).unwrap();
        assert_eq!(s.events(&id).unwrap(), all);
    }

    #[test]
    fn hex_ids_round_trip() {
        let a = host("x.example.com", "x");
        assert_eq!(super::parse_hex_id(&a.id.to_hex()), Some(a.id));
        assert_eq!(super::parse_hex_id("abc"), None);
    }
}
