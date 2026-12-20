//! Per-discipline records: what a feeding family keeps about an asset
//! that is neither a facet nor an event.
//!
//! pasm keeps its property record here (owner, criticality, state, the
//! site's attributes), under the discipline `pasm` and the asset's pasm
//! code.
//! plnt keeps its asset record here (the asset as the plant knows it:
//! its links to the plant's positions, locations and assemblies, its
//! point on a drawing, its attributes), under the discipline `plnt` and
//! the asset's plnt code.
//! A record is keyed by the asset, the discipline and a key of the
//! discipline's own, so one asset may carry two records of one
//! discipline (two register codes that turned out to be one thing).
//! A merge moves the absorbed asset's records to the asset that stays.
//! The history of a record is the discipline's events; the record holds
//! the current state.
//!
//! A discipline is a family's name, and a family that was renamed is the
//! same discipline ([`crate::renamed_families`]): a record written under
//! its old name is read, listed and deleted under its name of today, and
//! the next write of it stands under the name of today alone. Nothing is
//! rewritten before that.

use fndn_kv_stor_prs::ScanRange;
use ifas_entity::{AssetId, AssetResult};
use serde_json::Value;

use crate::renamed_families::{current, old_names};
use crate::{backend, UasmStore};

fn key(id: &AssetId, discipline: &str, k: &str) -> Vec<u8> {
    let mut out = id.0.to_vec();
    out.extend_from_slice(discipline.as_bytes());
    out.push(0);
    out.extend_from_slice(k.as_bytes());
    out
}

fn split(raw: &[u8]) -> Option<(AssetId, String, String)> {
    if raw.len() < 33 {
        return None;
    }
    let mut id = [0u8; 32];
    id.copy_from_slice(&raw[..32]);
    let rest = &raw[32..];
    let z = rest.iter().position(|b| *b == 0)?;
    Some((
        AssetId(id),
        String::from_utf8_lossy(&rest[..z]).into_owned(),
        String::from_utf8_lossy(&rest[z + 1..]).into_owned(),
    ))
}

impl UasmStore {
    /// Write the record `discipline`/`k` of asset `id` (replacing it).
    pub fn put_record(&self, id: &AssetId, discipline: &str, k: &str, value: &Value) -> AssetResult<()> {
        let bytes = serde_json::to_vec(value).map_err(backend)?;
        let discipline = current(discipline);
        self.wait(self.kv.put(&self.records, &key(id, discipline, k), &bytes)).map_err(backend)?;
        // the same record under a name the family had before: it is this one now
        for old in old_names(discipline) {
            let rk = key(id, old, k);
            if self.wait(self.kv.get(&self.records, &rk)).map_err(backend)?.is_some() {
                self.wait(self.kv.delete(&self.records, &rk)).map_err(backend)?;
            }
        }
        Ok(())
    }

    /// The record `discipline`/`k` of asset `id`.
    pub fn record(&self, id: &AssetId, discipline: &str, k: &str) -> AssetResult<Option<Value>> {
        let discipline = current(discipline);
        for d in std::iter::once(discipline).chain(old_names(discipline)) {
            if let Some(b) = self.wait(self.kv.get(&self.records, &key(id, d, k))).map_err(backend)? {
                return Ok(Some(serde_json::from_slice(&b).map_err(backend)?));
            }
        }
        Ok(None)
    }

    /// Remove the record `discipline`/`k` of asset `id`; `true` when there
    /// was one. The discipline's events stay: the record is the current
    /// state, the events its history.
    pub fn delete_record(&self, id: &AssetId, discipline: &str, k: &str) -> AssetResult<bool> {
        let discipline = current(discipline);
        let mut was = false;
        for d in std::iter::once(discipline).chain(old_names(discipline)) {
            let rk = key(id, d, k);
            if self.wait(self.kv.get(&self.records, &rk)).map_err(backend)?.is_some() {
                self.wait(self.kv.delete(&self.records, &rk)).map_err(backend)?;
                was = true;
            }
        }
        Ok(was)
    }

    /// Every record of `discipline` in the store: (asset, key, record),
    /// in key order.
    pub fn records_of(&self, discipline: &str) -> AssetResult<Vec<(AssetId, String, Value)>> {
        let rows = self.wait(self.kv.scan(&self.records, ScanRange::all())).map_err(backend)?;
        let discipline = current(discipline);
        let mut out = Vec::new();
        for (k, v) in rows {
            if let Some((id, d, key)) = split(&k) {
                if current(&d) == discipline {
                    out.push((id, key, serde_json::from_slice(&v).map_err(backend)?));
                }
            }
        }
        Ok(out)
    }

    /// Every record of asset `id`: (discipline, key, record).
    pub fn records_on(&self, id: &AssetId) -> AssetResult<Vec<(String, String, Value)>> {
        let rows = self.wait(self.kv.scan(&self.records, ScanRange::prefix(id.0.to_vec()))).map_err(backend)?;
        let mut out = Vec::new();
        for (k, v) in rows {
            if let Some((_, d, key)) = split(&k) {
                out.push((current(&d).to_string(), key, serde_json::from_slice(&v).map_err(backend)?));
            }
        }
        Ok(out)
    }

    /// Move `from`'s records to `to`; a record `to` already holds under
    /// the same discipline and key stays, and the clash is returned.
    pub(crate) fn move_records(&self, from: &AssetId, to: &AssetId) -> AssetResult<Vec<String>> {
        let mut clashes = Vec::new();
        for (d, k, v) in self.records_on(from)? {
            if self.record(to, &d, &k)?.is_some() {
                clashes.push(format!("record {d}/{k}: the kept asset's record stays"));
            } else {
                self.put_record(to, &d, &k, &v)?;
            }
            self.wait(self.kv.delete(&self.records, &key(from, &d, &k))).map_err(backend)?;
        }
        Ok(clashes)
    }
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::IdentityKey;
    use serde_json::json;

    #[test]
    fn records_are_kept_per_discipline_and_follow_a_merge() {
        let s = store();
        let mut a = thing("A");
        a.add_alias(IdentityKey::Serial { manufacturer: "x".into(), serial: "1".into() });
        let mut b = thing("B");
        b.add_alias(IdentityKey::Serial { manufacturer: "x".into(), serial: "1".into() });
        let (aid, bid) = (a.id, b.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        s.put_record(&aid, "pasm", "A", &json!({ "owner": "CC-1" })).unwrap();
        s.put_record(&bid, "pasm", "B", &json!({ "owner": "CC-2" })).unwrap();
        s.put_record(&bid, "other", "B", &json!(1)).unwrap();
        assert_eq!(s.records_of("pasm").unwrap().len(), 2);
        assert_eq!(s.record(&aid, "pasm", "A").unwrap().unwrap()["owner"], "CC-1");
        s.merge_into(&aid, &bid).unwrap();
        let on_a = s.records_on(&aid).unwrap();
        assert_eq!(on_a.len(), 3, "the absorbed asset's records moved: {on_a:?}");
        assert!(s.records_on(&bid).unwrap().is_empty());
        assert!(s.records_of("pasm").unwrap().iter().all(|(id, _, _)| *id == aid));
    }

    #[test]
    fn a_record_is_deleted_alone() {
        let s = store();
        let a = thing("D");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.put_record(&id, "plnt", "D", &json!({ "name": "pump" })).unwrap();
        s.put_record(&id, "pasm", "D", &json!({ "owner": "CC-1" })).unwrap();
        assert!(s.delete_record(&id, "plnt", "D").unwrap());
        assert!(!s.delete_record(&id, "plnt", "D").unwrap(), "a second delete finds none");
        assert!(s.record(&id, "plnt", "D").unwrap().is_none());
        assert_eq!(s.records_on(&id).unwrap().len(), 1, "the other discipline's record stays");
        assert!(s.get_asset(&id).unwrap().is_some(), "the asset stays");
    }

    #[test]
    fn a_nested_transaction_runs_inside_the_outer_one() {
        let s = store();
        let a = thing("N");
        let id = a.id;
        let r: crate::UasmResult<()> = s.atomically(|v| {
            v.put_asset(a)?;
            v.set_class(&id, "pump")?;
            Err(crate::UasmError::NotFound("stop".into()))
        });
        assert!(r.is_err());
        assert!(s.get_asset(&id).unwrap().is_none(), "the failed outer call leaves nothing, the inner class neither");
        s.atomically(|v| {
            v.put_asset(thing("N"))?;
            v.set_class(&id, "pump")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(s.get_asset(&id).unwrap().unwrap().class, "pump");
    }
}
