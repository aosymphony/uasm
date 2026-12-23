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
    /// merged into it (followed through their `merged` events).
    /// Each asset's own events keep the order of its log (their sequence
    /// numbers), whatever times they carry: an event copied in by a
    /// migration with its register's date stays before the `migrated`
    /// event of that run. The logs of the assets are interleaved by time;
    /// on equal times the asset read first (`id` itself, then the assets
    /// merged into it as their `merged` events name them) goes first.
    /// Each event is returned with the asset it was written on.
    pub fn history(&self, id: &AssetId) -> AssetResult<Vec<(AssetId, AssetEvent)>> {
        let mut logs: Vec<(AssetId, Vec<AssetEvent>)> = Vec::new();
        let mut todo = std::collections::VecDeque::from([*id]);
        let mut seen = std::collections::BTreeSet::new();
        while let Some(cur) = todo.pop_front() {
            if !seen.insert(cur) {
                continue;
            }
            let events = self.events(&cur)?;
            for e in &events {
                if e.what == "merged" {
                    if let Some(hex) = e.data.get("absorbed").and_then(|v| v.as_str()) {
                        if let Some(abs) = parse_hex_id(hex) {
                            todo.push_back(abs);
                        }
                    }
                }
            }
            logs.push((cur, events));
        }
        Ok(interleave(logs))
    }

    /// Every event in the store (all assets), in key order.
    pub fn event_count(&self) -> AssetResult<usize> {
        Ok(self.wait(self.kv.scan(&self.events, ScanRange::all())).map_err(backend)?.len())
    }
}

/// Merge `logs` (each in its own sequence order) into one list: each
/// log's order is kept; the next event is the earliest of the logs' next
/// events, on equal times the one of the log listed first.
fn interleave(logs: Vec<(AssetId, Vec<AssetEvent>)>) -> Vec<(AssetId, AssetEvent)> {
    let total = logs.iter().map(|(_, l)| l.len()).sum();
    let mut out = Vec::with_capacity(total);
    let mut heads: Vec<(AssetId, std::iter::Peekable<std::vec::IntoIter<AssetEvent>>)> =
        logs.into_iter().map(|(id, l)| (id, l.into_iter().peekable())).collect();
    loop {
        let mut pick: Option<(usize, DateTime<Utc>)> = None;
        for (i, (_, it)) in heads.iter_mut().enumerate() {
            if let Some(e) = it.peek() {
                if pick.is_none_or(|(_, at)| e.at < at) {
                    pick = Some((i, e.at));
                }
            }
        }
        let Some((i, _)) = pick else { break };
        let (id, it) = &mut heads[i];
        if let Some(e) = it.next() {
            out.push((*id, e));
        }
    }
    out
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
    fn a_log_keeps_its_order_whatever_times_its_events_carry() {
        // a register's event dated a day that, in UTC, is still ahead (its
        // local midnight has passed, UTC's not), then the run's own event now
        let s = store();
        let a = host("q.example.com", "q");
        let id = a.id;
        s.put_asset(a).unwrap();
        let now = chrono::Utc::now();
        let ahead = now + chrono::Duration::hours(1);
        s.append_event_as(&id, "aspm", "criticality-set", ahead, serde_json::json!({})).unwrap();
        s.append_event_as(&id, "asum", "migrated", now, serde_json::json!({})).unwrap();
        s.append_event_as(&id, "asum", "refreshed", now, serde_json::json!({})).unwrap();
        let whats: Vec<_> = s.history(&id).unwrap().into_iter().map(|(_, e)| e.what).collect();
        assert_eq!(whats[1..], ["criticality-set", "migrated", "refreshed"], "the log's order, not the times'");
    }

    #[test]
    fn logs_interleave_by_time_and_ties_go_to_the_log_read_first() {
        use super::{interleave, AssetEvent};
        let t = |s: i64| chrono::DateTime::from_timestamp(s, 0).unwrap();
        let ev = |seq, at, what: &str| AssetEvent { seq, at, family: "x".into(), what: what.into(), data: serde_json::Value::Null };
        let (a, b) = (host("a.example.com", "a").id, host("b.example.com", "b").id);
        let out = interleave(vec![
            (a, vec![ev(1, t(10), "a1"), ev(2, t(30), "a2"), ev(3, t(20), "a3")]),
            (b, vec![ev(1, t(10), "b1"), ev(2, t(25), "b2"), ev(3, t(40), "b3")]),
        ]);
        let whats: Vec<_> = out.iter().map(|(_, e)| e.what.as_str()).collect();
        assert_eq!(whats, ["a1", "b1", "b2", "a2", "a3", "b3"]);
        assert_eq!(out[1].0, b);
        // the same input gives the same order every time
        let again = interleave(vec![(a, vec![ev(1, t(5), "x"), ev(2, t(5), "y")]), (b, vec![ev(1, t(5), "z")])]);
        assert_eq!(again.iter().map(|(_, e)| e.what.as_str()).collect::<Vec<_>>(), ["x", "y", "z"]);
    }

    #[test]
    fn hex_ids_round_trip() {
        let a = host("x.example.com", "x");
        assert_eq!(super::parse_hex_id(&a.id.to_hex()), Some(a.id));
        assert_eq!(super::parse_hex_id("abc"), None);
    }
}
