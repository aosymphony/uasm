//! Split: a wrong merge undone, or two things one record held apart.
//!
//! [`AsumStore::split`] takes keys off an asset and makes a further asset
//! of them. When the keys came with a merge, the asset that was merged
//! comes back as the merge found it: its id, its name, its class, its
//! facets, its sightings and its tags — the state its log kept just before
//! its `merged-into` event — with only the named keys; its events go on.
//! Keys that came no other way make a new asset of the same kind, named
//! after the asset and the first key.
//! Its register record (owner, state) and the records the merge took from
//! it come back with it.
//! The asset split keeps its facets, its other records and its relationships;
//! both get an event (`split` on it, `split-from` on the other).

use ifas_entity::{Asset, AssetId, DiscoverySource, Fabric, IdentityKey, ProvenanceRecord};
use serde::{Deserialize, Serialize};

use crate::events::parse_hex_id;
use crate::{backend, AsumError, AsumResult, AsumStore};

/// What a split did, or would do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitReport {
    pub dry_run: bool,
    /// The asset the keys came off.
    pub from: String,
    pub from_name: String,
    /// The asset the keys make.
    pub to: String,
    pub to_name: String,
    /// The keys moved, as labels.
    pub keys: Vec<String>,
    /// `true` = the asset a merge took in, back as the merge found it.
    pub restored: bool,
}

/// Does `key` answer to the text `given` (its label or its canonical form,
/// case ignored)?
fn names(key: &IdentityKey, given: &str) -> bool {
    let g = given.trim().to_lowercase();
    key.label().to_lowercase() == g || key.canonical().to_lowercase() == g
}

impl AsumStore {
    /// Take the keys `given` off asset `id` and make a further asset of
    /// them (see the module doc). Every key must be one of the asset's
    /// aliases (its primary key stays). `commit = false`: a dry run that
    /// reports and writes nothing. All or nothing.
    pub fn split(&self, id: &AssetId, given: &[String], commit: bool) -> AsumResult<SplitReport> {
        let mut r = self.staged(commit, |v| v.split_in(id, given))?;
        r.dry_run = !commit;
        Ok(r)
    }

    fn split_in(&self, id: &AssetId, given: &[String]) -> AsumResult<SplitReport> {
        let mut asset = self.read_asset(id)?.ok_or_else(|| AsumError::NotFound(id.to_hex()))?;
        if given.iter().all(|g| g.trim().is_empty()) {
            return Err(AsumError::Refused("name the keys to split off".into()));
        }
        let mut keys: Vec<IdentityKey> = Vec::new();
        for g in given.iter().filter(|g| !g.trim().is_empty()) {
            if names(&asset.primary_identity, g) {
                return Err(AsumError::Refused(format!("{g} is the primary key of {}; it stays with the asset", asset.name)));
            }
            let k = asset.aliases.iter().find(|k| names(k, g)).cloned().ok_or_else(|| {
                AsumError::Refused(format!(
                    "{} has no key {g} (its keys: {})",
                    asset.name,
                    asset.aliases.iter().map(|k| k.label()).collect::<Vec<_>>().join(", ")
                ))
            })?;
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        // the asset a merge took in with these keys, as the merge found it
        let mut restored = None;
        let mut given_back = serde_json::Value::Null;
        for e in self.events(id)?.iter().rev().filter(|e| e.what == "merged") {
            let Some(abs) = e.data.get("absorbed").and_then(|v| v.as_str()).and_then(parse_hex_id) else { continue };
            let Some(into) = self.events(&abs)?.into_iter().rev().find(|x| x.what == "merged-into") else { continue };
            if into.seq < 2 {
                continue;
            }
            if let Some(Some(before)) = self.state_at(&abs, into.seq - 1)? {
                if keys.contains(&before.primary_identity) && self.read_asset(&abs)?.is_none() {
                    given_back = into.data;
                    restored = Some(before);
                    break;
                }
            }
        }
        let is_restored = restored.is_some();
        let mut new = match restored {
            Some(mut b) => {
                b.aliases.retain(|k| keys.contains(k));
                b
            }
            None => {
                let sighting = ProvenanceRecord::new(DiscoverySource::Manual, Fabric::Unknown, 1.0, "asum split");
                let mut n = Asset::new(keys[0].clone(), asset.kind.clone(), format!("{} ({})", asset.name, keys[0].label()), asset.meta.clone(), sighting);
                n.class = asset.class.clone();
                for k in keys.iter().skip(1) {
                    n.add_alias(k.clone());
                }
                n
            }
        };
        for k in &keys {
            if *k != new.primary_identity && !new.aliases.contains(k) {
                new.add_alias(k.clone());
            }
        }
        if new.id == asset.id || self.read_asset(&new.id)?.is_some() {
            return Err(AsumError::Refused(format!("an asset {} is in the register already", new.id.to_hex())));
        }
        asset.aliases.retain(|k| !keys.contains(k));
        self.write_asset(&asset)?;
        self.write_asset(&new)?;
        self.give_back(&asset.id, &new.id, &given_back)?;
        let labels: Vec<String> = keys.iter().map(|k| k.label()).collect();
        self.append_event(&asset.id, "split", serde_json::json!({ "into": new.id.to_hex(), "keys": labels }))?;
        self.append_event(&new.id, "split-from", serde_json::json!({ "from": asset.id.to_hex(), "keys": labels, "restored": is_restored }))?;
        Ok(SplitReport {
            dry_run: false,
            from: asset.id.to_hex(),
            from_name: asset.name.clone(),
            to: new.id.to_hex(),
            to_name: new.name.clone(),
            keys: labels,
            restored: is_restored,
        })
    }

    /// What a merge took from an asset, back to it: its register record and
    /// its records (`said`: the data of its `merged-into` event; a merge
    /// from before these were named gives nothing back). A record changed
    /// since the merge comes back as it is now.
    fn give_back(&self, from: &AssetId, to: &AssetId, said: &serde_json::Value) -> AsumResult<()> {
        if let Ok(Some(m)) = serde_json::from_value::<Option<asfm_asset::ManagedAsset>>(said["register"].clone()) {
            self.wait(self.register.put(&m)).map_err(backend)?;
        }
        for r in said["records"].as_array().into_iter().flatten() {
            let (Some(d), Some(k)) = (r["discipline"].as_str(), r["key"].as_str()) else { continue };
            // the asset that stayed kept its own record where both had one
            let both = r["both"] == true;
            let now = if both { None } else { self.record(from, d, k)? };
            self.put_record(to, d, k, now.as_ref().unwrap_or(&r["value"]))?;
            if now.is_some() {
                self.delete_record(from, d, k)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::IdentityKey;

    #[test]
    fn a_merge_split_again_brings_the_merged_asset_back() {
        let s = store();
        let (a, mut b) = (host("m1.example.com", "m1"), host("m2.example.com", "m2"));
        b.tags.insert("rack=7".into());
        let (ia, ib) = (a.id, b.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        s.merge_into(&ia, &ib).unwrap();
        assert!(s.get_asset(&ib).unwrap().is_none());
        let key = "fqdn:m2.example.com".to_string();
        // a dry run reports and writes nothing
        let dry = s.split(&ia, std::slice::from_ref(&key), false).unwrap();
        assert!(dry.dry_run && dry.restored);
        assert!(s.get_asset(&ib).unwrap().is_none());
        let r = s.split(&ia, &[key], true).unwrap();
        assert_eq!((r.to.as_str(), r.restored), (ib.to_hex().as_str(), true));
        let back = s.get_asset(&ib).unwrap().unwrap();
        assert_eq!(back.name, "m2");
        assert!(back.tags.contains("rack=7"), "the state before the merge");
        let a = s.get_asset(&ia).unwrap().unwrap();
        assert!(!a.aliases.contains(&IdentityKey::Fqdn { name: "m2.example.com".into() }));
        assert_eq!(s.asset_by_identity(&IdentityKey::Fqdn { name: "m2.example.com".into() }).unwrap().unwrap().id, ib);
        assert_eq!(s.events(&ib).unwrap().last().unwrap().what, "split-from");
        assert_eq!(s.events(&ia).unwrap().last().unwrap().what, "split");
        assert_eq!(s.verify_asset(&ia).unwrap().state, "agrees");
        assert_eq!(s.verify_asset(&ib).unwrap().state, "agrees");
    }

    #[test]
    fn the_primary_key_and_an_unknown_key_are_refused() {
        let s = store();
        let a = host("p1.example.com", "p1");
        let ia = a.id;
        s.put_asset(a).unwrap();
        assert!(s.split(&ia, &["fqdn:p1.example.com".into()], true).is_err(), "the primary key stays");
        assert!(s.split(&ia, &["fqdn:nowhere".into()], true).is_err());
        assert!(s.split(&ia, &[], true).is_err());
    }
}
