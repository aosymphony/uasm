//! Merge by serial: the serial number is the natural join.
//!
//! The same CT scanner shows up as a serial on pasm's nameplate and as an
//! SMBIOS or SNMP serial in discovery.
//! Assets that carry the same `Serial` identity (as their primary key or
//! as an alias) are one asset: [`UasmStore::merge_by_serial`] unites them
//! with the store's `merge_identities`, and every key stays as an alias.
//!
//! The asset that keeps its id is the one the register has known longest
//! (the earliest `first_seen`; the lowest id on a tie), so an id that
//! other records already name does not move.

use std::collections::BTreeMap;

use iasf_entity::store::AssetStore;
use iasf_entity::{Asset, AssetId, IdentityKey};
use serde::{Deserialize, Serialize};

use crate::{UasmResult, UasmStore};

/// One set of assets that share a serial.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeGroup {
    /// The serial they share (`serial:siemens/CT4711`).
    pub serial: String,
    /// The asset that stays.
    pub primary: String,
    pub primary_name: String,
    /// The assets united into it.
    pub absorbed: Vec<String>,
    /// Every field where they held different values (the primary's kept).
    pub conflicts: Vec<String>,
}

fn serial_keys(a: &Asset) -> Vec<String> {
    std::iter::once(&a.primary_identity)
        .chain(a.aliases.iter())
        .filter(|k| matches!(k, IdentityKey::Serial { .. }))
        .map(|k| k.canonical())
        .collect()
}

/// Which of two assets keeps its id in a merge: the one the register has
/// known longest (the earliest `first_seen`), the lowest id on a tie.
/// Returns (kept, absorbed).
pub(crate) fn elder<'a>(a: &'a Asset, b: &'a Asset) -> (&'a Asset, &'a Asset) {
    if (a.first_seen, a.id.0) <= (b.first_seen, b.id.0) {
        (a, b)
    } else {
        (b, a)
    }
}

/// The groups of assets sharing a serial, each ordered primary first.
pub(crate) fn groups(assets: &[Asset]) -> Vec<(String, Vec<Asset>)> {
    // union-find over asset indices, joined by shared serial keys
    let mut parent: Vec<usize> = (0..assets.len()).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while p[r] != r {
            r = p[r];
        }
        let mut c = i;
        while p[c] != r {
            let n = p[c];
            p[c] = r;
            c = n;
        }
        r
    }
    let mut first_holder: BTreeMap<String, usize> = BTreeMap::new();
    let mut label: BTreeMap<String, String> = BTreeMap::new();
    for (i, a) in assets.iter().enumerate() {
        for k in std::iter::once(&a.primary_identity).chain(a.aliases.iter()) {
            if matches!(k, IdentityKey::Serial { .. }) {
                label.entry(k.canonical()).or_insert_with(|| k.label());
            }
        }
        for k in serial_keys(a) {
            match first_holder.get(&k) {
                Some(&j) => {
                    let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                    if ri != rj {
                        parent[ri] = rj;
                    }
                }
                None => {
                    first_holder.insert(k, i);
                }
            }
        }
    }
    let mut by_root: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..assets.len() {
        let r = find(&mut parent, i);
        by_root.entry(r).or_default().push(i);
    }
    let mut out = Vec::new();
    for (_, members) in by_root {
        if members.len() < 2 {
            continue;
        }
        let mut group: Vec<Asset> = members.iter().map(|&i| assets[i].clone()).collect();
        group.sort_by(|a, b| a.first_seen.cmp(&b.first_seen).then(a.id.0.cmp(&b.id.0)));
        // the serial the group is named by: the first one its members share
        let keys: Vec<String> = serial_keys(&group[0]);
        let shared = keys
            .iter()
            .find(|k| group[1..].iter().any(|g| serial_keys(g).contains(k)))
            .or(keys.first())
            .cloned()
            .unwrap_or_default();
        out.push((label.get(&shared).cloned().unwrap_or(shared), group));
    }
    out
}

impl UasmStore {
    /// Unite every set of assets that share a serial. `dry_run` computes
    /// exactly what a real run would merge, with its conflicts, and
    /// writes nothing. A real run is one write transaction.
    pub fn merge_by_serial(&self, dry_run: bool) -> UasmResult<Vec<MergeGroup>> {
        self.staged(!dry_run, |v| v.merge_by_serial_in())
    }

    pub(crate) fn merge_by_serial_in(&self) -> UasmResult<Vec<MergeGroup>> {
        let assets = self.all_assets()?;
        let mut out = Vec::new();
        for (serial, group) in groups(&assets) {
            let primary: AssetId = group[0].id;
            let mut absorbed = Vec::new();
            let mut conflicts = Vec::new();
            for sec in &group[1..] {
                let (_, mut cs) = self.merge_into(&primary, &sec.id)?;
                absorbed.push(sec.id.to_hex());
                conflicts.append(&mut cs);
            }
            out.push(MergeGroup {
                serial,
                primary: primary.to_hex(),
                primary_name: group[0].name.clone(),
                absorbed,
                conflicts,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use iasf_entity::store::AssetStore;
    use iasf_entity::{FacetEvidence, FacetKind, IdentityKey};
    use serde_json::json;

    #[test]
    fn assets_sharing_a_serial_become_one() {
        let s = store();
        // the nameplate: a register code with the serial as an alias
        let mut plate = thing("CT-01").with_class("ct-scanner");
        plate.add_alias(IdentityKey::Serial { manufacturer: "Siemens".into(), serial: "CT-4711".into() });
        let pid = plate.id;
        s.put_asset(plate).unwrap();
        s.set_facet(&pid, FacetKind::Physical, json!({ "manufacturer": "Siemens", "serial": "CT-4711", "place": "radiology" }), FacetEvidence::new("pasm", 1.0)).unwrap();
        // discovery: the same serial read over SNMP, a later first sighting
        std::thread::sleep(std::time::Duration::from_millis(5));
        let mut seen = host("ct.example.com", "ct console");
        seen.add_alias(IdentityKey::Serial { manufacturer: "siemens".into(), serial: "ct4711".into() });
        let did = seen.id;
        s.put_asset(seen).unwrap();
        s.set_facet(&did, FacetKind::Physical, json!({ "serial": "CT4711", "place": "room 2" }), FacetEvidence::new("disc", 0.9)).unwrap();
        // an unrelated asset stays out of it
        s.put_asset(host("other.example.com", "other")).unwrap();

        let dry = s.merge_by_serial(true).unwrap();
        assert_eq!(dry.len(), 1);
        assert_eq!(dry[0].primary, pid.to_hex(), "the asset known longest stays");
        assert_eq!(dry[0].absorbed, [did.to_hex()]);
        assert!(dry[0].conflicts.iter().any(|c| c.starts_with("physical.place")), "{:?}", dry[0].conflicts);
        assert_eq!(s.stats().unwrap().asset_count, 3, "a dry run writes nothing");

        let real = s.merge_by_serial(false).unwrap();
        assert_eq!(real, dry, "the real run does what the dry run said");
        assert_eq!(s.stats().unwrap().asset_count, 2);
        let one = s.get_asset(&pid).unwrap().unwrap();
        assert_eq!(one.facets.physical.as_ref().unwrap().place, "radiology", "the primary's value is kept");
        assert_eq!(s.by_code("test", "CT-01").unwrap().unwrap().id, pid);
        assert_eq!(s.asset_by_identity(&IdentityKey::Fqdn { name: "ct.example.com".into() }).unwrap().unwrap().id, pid, "every key stays");
        // the history follows the merge
        let h = s.history(&pid).unwrap();
        assert!(h.iter().any(|(id, e)| *id == did && e.family == "disc"), "the absorbed asset's events are part of the history");
        assert!(s.merge_by_serial(false).unwrap().is_empty(), "nothing left to merge");
    }
}
