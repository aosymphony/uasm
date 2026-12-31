//! The event log: every change of an asset is an event, and nothing in
//! the log is ever edited or deleted.
//!
//! The log lives in its own column family (`uasm.events`) in the same
//! kv as the assets.
//! The key is the asset id followed by the event's sequence number
//! (u64, big-endian), so one asset's events read back in order.
//! The store offers append and read; it has no call that changes or
//! removes an event.
//! An asset that is merged into another or retired keeps its events.
//!
//! Beside each event the store keeps the asset AS THE EVENT LEFT IT
//! (`uasm.states`, the same key; `null` once the asset is retired or
//! merged away). The present of an asset is its latest state; the
//! register as of a past moment is every asset's state at its last event
//! up to that moment. [`AsumStore::verify_asset`] checks that the stored
//! asset is what its log says: a write that left no event shows as drift.

use chrono::{DateTime, Utc};
use fndn_kv_stor_prs::ScanRange;
use ifas_entity::{Asset, AssetId, AssetResult};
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
    /// THE SEAL: the SHA-256 (hex) of the asset's previous event as it is
    /// stored; empty on the first event and on events written before the
    /// log was sealed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prev: String,
    /// The SHA-256 (hex) of the state this event left (`uasm.states`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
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
        // the asset as this event leaves it (null = no longer in the register)
        let state = match self.wait(self.kv.get(&self.assets, &id.0)).map_err(backend)? {
            Some(b) => b.to_vec(),
            None => b"null".to_vec(),
        };
        // the seal: the previous event as stored, and the state left
        let prev = match seq {
            1 => String::new(),
            _ => self.wait(self.kv.get(&self.events, &key(id, seq - 1))).map_err(backend)?.map(|b| sha256_hex(&b)).unwrap_or_default(),
        };
        let ev = AssetEvent { seq, at, family: family.to_string(), what: what.to_string(), data, prev, state: sha256_hex(&state) };
        let bytes = serde_json::to_vec(&ev).map_err(backend)?;
        self.wait(self.kv.put(&self.events, &key(id, seq), &bytes)).map_err(backend)?;
        self.wait(self.kv.put(&self.states, &key(id, seq), &state)).map_err(backend)?;
        // what a subscription wants is queued with the change itself
        self.enqueue(id, &ev)?;
        Ok(ev)
    }

    /// The asset as event `seq` of `id` left it: `Some(None)` = it was no
    /// longer in the register (retired, merged away); `None` = the event
    /// was written before the log kept states.
    pub fn state_at(&self, id: &AssetId, seq: u64) -> AssetResult<Option<Option<Asset>>> {
        match self.wait(self.kv.get(&self.states, &key(id, seq))).map_err(backend)? {
            Some(b) => Ok(Some(serde_json::from_slice::<Option<Asset>>(&b).map_err(backend)?)),
            None => Ok(None),
        }
    }

    /// Every asset id the log knows (assets of today, retired ones and
    /// merged-away ones), in key order.
    pub fn logged_ids(&self) -> AssetResult<Vec<AssetId>> {
        let rows = self.wait(self.kv.scan(&self.events, ScanRange::all())).map_err(backend)?;
        let mut out: Vec<AssetId> = Vec::new();
        for (k, _) in rows {
            if k.len() >= 32 {
                let mut b = [0u8; 32];
                b.copy_from_slice(&k[..32]);
                if out.last() != Some(&AssetId(b)) {
                    out.push(AssetId(b));
                }
            }
        }
        Ok(out)
    }

    /// Is the log of `id` as it was written? Every sealed event must name
    /// the previous event as it is stored now and the state it left; the
    /// sequence must have no hole. Events written before the log was
    /// sealed are counted, not checked.
    pub fn verify_history(&self, id: &AssetId) -> AssetResult<Sealed> {
        let rows = self.wait(self.kv.scan(&self.events, ScanRange::prefix(id.0.to_vec()))).map_err(backend)?;
        let mut out = Sealed { id: id.to_hex(), events: rows.len() as u64, ..Default::default() };
        let mut before: Option<(u64, Vec<u8>, bool)> = None;
        for (_, raw) in &rows {
            let e: AssetEvent = match serde_json::from_slice(raw) {
                Ok(e) => e,
                Err(err) => {
                    out.broken.push(format!("an event does not read: {err}"));
                    continue;
                }
            };
            let sealed = !e.state.is_empty();
            if let Some((seq, praw, psealed)) = &before {
                if e.seq != seq + 1 {
                    out.broken.push(format!("event {} follows event {seq}: an event is missing", e.seq));
                }
                if sealed && *psealed && e.prev.is_empty() {
                    out.broken.push(format!("event {} does not name event {seq}", e.seq));
                }
                if sealed && !e.prev.is_empty() && e.prev != sha256_hex(praw) {
                    out.broken.push(format!("event {}: event {seq} is not as it was written", e.seq));
                }
                if *psealed && !sealed {
                    out.broken.push(format!("event {} carries no seal after a sealed one", e.seq));
                }
            } else if e.seq != 1 {
                out.broken.push(format!("the log starts at event {}: an event is missing", e.seq));
            }
            if sealed {
                out.sealed += 1;
                match self.wait(self.kv.get(&self.states, &key(id, e.seq))).map_err(backend)? {
                    Some(st) if sha256_hex(&st) == e.state => {}
                    Some(_) => out.broken.push(format!("event {}: the state it left is not as it was written", e.seq)),
                    None => out.broken.push(format!("event {}: the state it left is gone", e.seq)),
                }
            }
            before = Some((e.seq, raw.to_vec(), sealed));
        }
        out.state = if !out.broken.is_empty() {
            "broken".into()
        } else if out.sealed == 0 {
            "unsealed".into()
        } else {
            "intact".into()
        };
        Ok(out)
    }

    /// Does the stored asset agree with its log? The latest state the log
    /// holds is compared with the stored record, sightings aside (a
    /// further sighting that changes nothing is provenance, not an event).
    pub fn verify_asset(&self, id: &AssetId) -> AssetResult<Verdict> {
        let stored = self.read_asset(id)?;
        let events = self.events(id)?;
        let mut latest = None;
        for e in events.iter().rev() {
            if let Some(st) = self.state_at(id, e.seq)? {
                latest = Some((e.seq, st));
                break;
            }
        }
        let hex = id.to_hex();
        let name = stored.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        let (state, seq, reason) = match (&stored, latest) {
            (_, None) if events.is_empty() => ("drift", 0, "the asset has no event at all".to_string()),
            (_, None) => ("unrecorded", events.last().map(|e| e.seq).unwrap_or(0), "its events were written before the log kept states".to_string()),
            (None, Some((seq, None))) => ("agrees", seq, "retired or merged away, as its log says".to_string()),
            (Some(_), Some((seq, None))) => ("drift", seq, "the log says it left the register, the store holds it".to_string()),
            (None, Some((seq, Some(_)))) => ("drift", seq, "the log holds it, the store does not".to_string()),
            (Some(a), Some((seq, Some(b)))) => {
                let diff = differing_fields(a, &b);
                if diff.is_empty() {
                    ("agrees", seq, String::new())
                } else {
                    ("drift", seq, format!("written without an event: {}", diff.join(", ")))
                }
            }
        };
        Ok(Verdict { id: hex, name, state: state.into(), seq, reason })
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

/// What [`AsumStore::verify_history`] found for one asset's log.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Sealed {
    pub id: String,
    /// `intact` · `broken` · `unsealed` (every event older than the seal)
    pub state: String,
    pub events: u64,
    pub sealed: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broken: Vec<String>,
}

/// SHA-256 of `b`, lower-case hex.
pub fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// What [`AsumStore::verify_asset`] found for one asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// `agrees` · `drift` · `unrecorded` (events older than the states)
    pub state: String,
    /// The event whose state was compared.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// The asset's fields the log speaks for: everything but its provenance
/// (the sightings `provenance`, `first_seen`, `last_seen`, and each
/// facet's `evidence`), with the unordered tags sorted.
pub fn logged_view(a: &Asset) -> serde_json::Map<String, serde_json::Value> {
    let mut v = match serde_json::to_value(a) {
        Ok(serde_json::Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    for k in ["provenance", "first_seen", "last_seen"] {
        v.remove(k);
    }
    if v.contains_key("facets") {
        v.insert("facets".into(), crate::facets::values_only(&a.facets));
    }
    if let Some(serde_json::Value::Array(t)) = v.get_mut("tags") {
        t.sort_by_key(|x| x.to_string());
    }
    v
}

/// The top-level fields in which two assets differ, the log's view.
pub fn differing_fields(a: &Asset, b: &Asset) -> Vec<String> {
    let (x, y) = (logged_view(a), logged_view(b));
    let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter().filter(|k| x.get(*k) != y.get(*k)).cloned().collect()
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
    if h.len() != 64 || !h.is_ascii() {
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

    // tests: verify asset

    #[test]
    fn every_event_keeps_the_state_it_left_and_the_store_agrees_with_its_log() {
        let s = store();
        let a = host("q.example.com", "q");
        let id = a.id;
        s.put_asset(a).unwrap();
        let st = s.state_at(&id, 1).unwrap().expect("a state is kept").expect("the asset is there");
        assert_eq!(st.name, "q");
        assert_eq!(s.verify_asset(&id).unwrap().state, "agrees");
        // a facet set is an event with its state
        s.set_facet(&id, ifas_entity::FacetKind::Data, serde_json::json!({ "classification": "internal" }), ifas_entity::FacetEvidence::new("asum", 1.0)).unwrap();
        assert_eq!(s.verify_asset(&id).unwrap().state, "agrees");
        // a write that leaves no event is drift
        let mut b = s.get_asset(&id).unwrap().unwrap();
        b.name = "renamed behind the log".into();
        s.write_asset(&b).unwrap();
        let v = s.verify_asset(&id).unwrap();
        assert_eq!(v.state, "drift");
        assert!(v.reason.contains("name"), "{v:?}");
    }

    #[test]
    fn a_retired_asset_keeps_its_last_state_and_agrees() {
        let s = store();
        let a = host("r.example.com", "r");
        let id = a.id;
        s.put_asset(a).unwrap();
        assert!(s.delete_asset(&id).unwrap());
        let ev = s.events(&id).unwrap();
        assert_eq!(ev.last().unwrap().what, "retired");
        assert_eq!(s.state_at(&id, ev.last().unwrap().seq).unwrap(), Some(None), "retired: no longer in the register");
        assert_eq!(s.state_at(&id, 1).unwrap().unwrap().unwrap().name, "r", "the state before stays");
        assert_eq!(s.verify_asset(&id).unwrap().state, "agrees");
        assert!(s.logged_ids().unwrap().contains(&id));
    }

    #[test]
    fn relationships_are_events_on_both_assets() {
        let s = store();
        let (a, b) = (host("s1.example.com", "s1"), host("s2.example.com", "s2"));
        let (ia, ib) = (a.id, b.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        let rel = ifas_entity::Relationship::new(ia, ib, ifas_entity::RelationshipKind::DependsOn, sighting());
        s.put_relationship(rel.clone()).unwrap();
        s.put_relationship(rel).unwrap();
        let what = |id| s.events(id).unwrap().iter().map(|e| e.what.clone()).collect::<Vec<_>>();
        assert_eq!(what(&ia), ["created", "related"], "a further sighting of the edge is no event");
        assert_eq!(what(&ib), ["created", "related"]);
        assert!(s.delete_relationship(&ia, &ib, ifas_entity::RelationshipKind::DependsOn).unwrap());
        assert_eq!(what(&ia).last().unwrap(), "unrelated");
        assert_eq!(what(&ib).last().unwrap(), "unrelated");
        assert_eq!(s.verify_asset(&ia).unwrap().state, "agrees");
    }

    // tests: verify history

    #[test]
    fn the_log_is_sealed_and_a_changed_event_or_state_is_found() {
        let s = store();
        let a = host("seal.example.com", "seal");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.append_event(&id, "inspected", serde_json::json!({})).unwrap();
        s.append_event(&id, "inspected", serde_json::json!({ "again": true })).unwrap();
        let v = s.verify_history(&id).unwrap();
        assert_eq!((v.state.as_str(), v.events, v.sealed), ("intact", 3, 3), "{v:?}");
        // an event rewritten behind the log's back
        let mut e2: super::AssetEvent = serde_json::from_slice(&s.wait(s.kv.get(&s.events, &super::key(&id, 2))).unwrap().unwrap()).unwrap();
        e2.data = serde_json::json!({ "forged": true });
        s.wait(s.kv.put(&s.events, &super::key(&id, 2), &serde_json::to_vec(&e2).unwrap())).unwrap();
        let v = s.verify_history(&id).unwrap();
        assert_eq!(v.state, "broken");
        assert!(v.broken.iter().any(|b| b.contains("event 2 is not as it was written")), "{v:?}");
        // a state rewritten
        let t = host("seal2.example.com", "seal2");
        let tid = t.id;
        s.put_asset(t).unwrap();
        s.wait(s.kv.put(&s.states, &super::key(&tid, 1), b"null")).unwrap();
        assert!(s.verify_history(&tid).unwrap().broken.iter().any(|b| b.contains("state")));
        // an event removed
        let u = host("seal3.example.com", "seal3");
        let uid = u.id;
        s.put_asset(u).unwrap();
        s.append_event(&uid, "inspected", serde_json::json!({})).unwrap();
        s.append_event(&uid, "inspected", serde_json::json!({})).unwrap();
        s.wait(s.kv.delete(&s.events, &super::key(&uid, 2))).unwrap();
        assert!(s.verify_history(&uid).unwrap().broken.iter().any(|b| b.contains("missing")));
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
        let ev = |seq, at, what: &str| AssetEvent { seq, at, family: "x".into(), what: what.into(), data: serde_json::Value::Null, prev: String::new(), state: String::new() };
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
