//! Merge by serial: the serial number is the natural join.
//!
//! The same CT scanner shows up as a serial on aspm's nameplate and as an
//! SMBIOS or SNMP serial in discovery.
//! Assets that carry the same `Serial` identity (as their primary key or
//! as an alias) are one asset: [`AsumStore::merge_by_serial`] unites them
//! with the store's `merge_identities`, and every key stays as an alias.
//!
//! The asset that keeps its id is the one the register has known longest
//! (the earliest `first_seen`; the lowest id on a tie), so an id that
//! other records already name does not move.

use std::collections::{BTreeMap, BTreeSet};

use ifas_entity::store::AssetStore;
use ifas_entity::{Asset, AssetId, IdentityKey};
use serde::{Deserialize, Serialize};

use crate::rules::{Rules, Verdict};
use crate::{AsumResult, AsumStore};

/// One set of assets that are one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeGroup {
    /// What they share: the serial (`serial:siemens/CT4711`), or the rule
    /// and its values.
    pub serial: String,
    /// The asset that stays.
    pub primary: String,
    pub primary_name: String,
    /// The assets united into it.
    pub absorbed: Vec<String>,
    /// Every field where they held different values (the primary's kept).
    pub conflicts: Vec<String>,
    /// The identify rule that made them one.
    #[serde(default)]
    pub rule: String,
    /// The fields an authority decided in a reconciliation
    /// ([`crate::reconcile`]): whose value is kept, whose dropped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authority: Vec<String>,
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

/// The sets of assets joined by the marks they share, `out` left aside.
fn joined(rules: &Rules, assets: &[Asset], marks: &[Vec<String>], out: &BTreeSet<usize>) -> Vec<Vec<usize>> {
    // union-find over asset indices, joined by shared marks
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
    let mut holders: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, a) in assets.iter().enumerate().filter(|(i, _)| !out.contains(i)) {
        for k in &marks[i] {
            let held = holders.entry(k).or_default();
            for &j in held.iter() {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj && matches!(rules.verdict(a, &assets[j]), Verdict::Same(_)) {
                    parent[ri] = rj;
                }
            }
            held.push(i);
        }
    }
    let mut by_root: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in (0..assets.len()).filter(|i| !out.contains(i)) {
        let r = find(&mut parent, i);
        by_root.entry(r).or_default().push(i);
    }
    by_root.into_values().filter(|m| m.len() > 1).collect()
}

/// THE SETS WHOSE MEMBERS ALL AGREE. A record that is one with two assets
/// which are NOT one (a name two machines with different serials had, one
/// after the other) says nothing about which of them it is: it is left out,
/// and the sets are made again without it. A set that still holds two
/// different things is no set. Two machines are never united through a third.
fn agreeing(rules: &Rules, assets: &[Asset], marks: &[Vec<String>]) -> Vec<Vec<usize>> {
    let mut out = BTreeSet::new();
    loop {
        let sets = joined(rules, assets, marks, &out);
        let before = out.len();
        let mut good = Vec::new();
        for m in sets {
            let differ: Vec<(usize, usize)> = m
                .iter()
                .enumerate()
                .flat_map(|(x, a)| m[x + 1..].iter().map(move |b| (*a, *b)))
                .filter(|(a, b)| matches!(rules.verdict(&assets[*a], &assets[*b]), Verdict::Different(_)))
                .collect();
            if differ.is_empty() {
                good.push(m);
                continue;
            }
            let same = |a: usize, b: usize| a != b && matches!(rules.verdict(&assets[a], &assets[b]), Verdict::Same(_));
            out.extend(m.iter().copied().filter(|c| differ.iter().any(|(a, b)| same(*c, *a) && same(*c, *b))));
        }
        if out.len() == before {
            return good;
        }
    }
}

/// The groups of assets the rules make one, each ordered primary first and
/// named by the first thing two of its members share, with the rule that
/// joined them. Two assets that share a mark are joined only when the
/// rules' verdict ([`Rules::verdict`]) says they are one: a rule of an
/// earlier priority whose values differ keeps them apart.
pub(crate) fn groups(rules: &Rules, assets: &[Asset]) -> Vec<(String, String, Vec<Asset>)> {
    let mut label: BTreeMap<String, String> = BTreeMap::new();
    let marks: Vec<Vec<String>> = assets.iter().map(|a| rules.marks(a)).collect();
    for a in assets {
        for k in std::iter::once(&a.primary_identity).chain(a.aliases.iter()) {
            if matches!(k, IdentityKey::Serial { .. }) {
                label.entry(k.canonical()).or_insert_with(|| k.label());
            }
        }
    }
    let mut out = Vec::new();
    for members in agreeing(rules, assets, &marks) {
        let mut group: Vec<Asset> = members.iter().map(|&i| assets[i].clone()).collect();
        group.sort_by(|a, b| a.first_seen.cmp(&b.first_seen).then(a.id.0.cmp(&b.id.0)));
        let mut seen = BTreeMap::new();
        for m in members.iter().flat_map(|&i| marks[i].iter().collect::<BTreeSet<_>>()) {
            *seen.entry(m).or_insert(0) += 1;
        }
        let shared = seen.iter().find(|(_, n)| **n > 1).map(|(m, _)| m.to_string()).unwrap_or_default();
        let rule = group
            .iter()
            .enumerate()
            .flat_map(|(x, a)| group[x + 1..].iter().map(move |b| (a, b)))
            .find_map(|(a, b)| match rules.verdict(a, b) {
                Verdict::Same(r) => Some(r),
                _ => None,
            })
            .unwrap_or_default();
        out.push((label.get(&shared).cloned().unwrap_or(shared), rule, group));
    }
    out
}

impl AsumStore {
    /// Unite every set of assets that share a serial. `dry_run` computes
    /// exactly what a real run would merge, with its conflicts, and
    /// writes nothing. A real run is one write transaction.
    pub fn merge_by_serial(&self, dry_run: bool) -> AsumResult<Vec<MergeGroup>> {
        self.staged(!dry_run, |v| v.merge_by_serial_in())
    }

    /// The same by the estate's own identify rules ([`crate::rules`];
    /// without any, by serial).
    pub fn merge_by_rules(&self, dry_run: bool) -> AsumResult<Vec<MergeGroup>> {
        self.staged(!dry_run, |v| v.merge_in(&v.rules()?))
    }

    pub(crate) fn merge_by_serial_in(&self) -> AsumResult<Vec<MergeGroup>> {
        self.merge_in(&Rules::default())
    }

    /// What a merge by `rules` would unite now (the rules need not be the
    /// estate's yet): computed on a staging view, nothing written.
    pub fn merge_preview(&self, rules: &Rules) -> AsumResult<Vec<MergeGroup>> {
        self.staged(false, |v| v.merge_in(rules))
    }

    pub(crate) fn merge_in(&self, rules: &Rules) -> AsumResult<Vec<MergeGroup>> {
        let assets = self.all_assets()?;
        let mut out = Vec::new();
        for (serial, rule, group) in groups(rules, &assets) {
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
                rule,
                authority: Vec::new(),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{FacetEvidence, FacetKind, IdentityKey};
    use serde_json::json;

    #[test]
    fn assets_sharing_a_serial_become_one() {
        let s = store();
        // the nameplate: a register code with the serial as an alias
        let mut plate = thing("CT-01").with_class("ct-scanner");
        plate.add_alias(IdentityKey::Serial { manufacturer: "Siemens".into(), serial: "CT-4711".into() });
        let pid = plate.id;
        s.put_asset(plate).unwrap();
        s.set_facet(&pid, FacetKind::Physical, json!({ "manufacturer": "Siemens", "serial": "CT-4711", "place": "radiology" }), FacetEvidence::new("aspm", 1.0)).unwrap();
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

    // tests: merge assets
    #[test]
    fn two_machines_with_different_serials_are_never_united_through_a_third() {
        use crate::rules::{Identify, Rules};
        let rule = |name: &str, key: &str, priority| Identify { name: name.into(), keys: vec![key.into()], class: String::new(), priority };
        let mut rules = Rules::default();
        rules.define(rule("serial", "serial", 1)).unwrap();
        rules.define(rule("name", "name", 2)).unwrap();
        let s = store();
        let with = |code: &str, serial: &str| {
            let mut a = thing(code);
            a.name = "web-01".into();
            if !serial.is_empty() {
                a.add_alias(IdentityKey::Serial { manufacturer: "x".into(), serial: serial.into() });
            }
            a
        };
        // the machine, its successor under the same name, and a record that has only the name
        for a in [with("OLD", "S-1"), with("NEW", "S-2"), with("NAME", "")] {
            s.put_asset(a).unwrap();
        }
        assert!(s.merge_preview(&rules).unwrap().is_empty(), "which of the two the third is, nobody knows");
        // a second record of the first machine is still united with it
        s.put_asset(with("OLD-2", "S-1")).unwrap();
        let g = s.merge_preview(&rules).unwrap();
        assert_eq!((g.len(), g[0].absorbed.len(), g[0].rule.as_str()), (1, 1, "serial"));
    }

    // tests: merge assets, split asset
    #[test]
    fn a_merge_names_the_owner_it_drops_and_a_split_gives_everything_back() {
        use crate::manage::tests::ACT;
        use asfm_asset::Lifecycle;
        let s = store();
        let (a, b) = (host("o1.example.com", "o1"), host("o2.example.com", "o2"));
        let (ia, ib) = (a.id, b.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        s.adopt(&ia, "ops", Lifecycle::Deployed, ACT).unwrap();
        s.adopt(&ib, "finance", Lifecycle::InStock, ACT).unwrap();
        s.put_record(&ib, "aspm", "B", &json!({ "cost": 5 })).unwrap();
        let (_, conflicts) = s.merge_into(&ia, &ib).unwrap();
        assert!(conflicts.iter().any(|c| c == "owner: ops kept, finance dropped"), "{conflicts:?}");
        assert!(conflicts.iter().any(|c| c.starts_with("state: ")), "{conflicts:?}");
        s.split(&ia, &["fqdn:o2.example.com".into()], true).unwrap();
        let m = s.managed(&ib).unwrap().unwrap();
        assert_eq!((m.owner.as_deref(), m.lifecycle), (Some("finance"), Lifecycle::InStock));
        assert_eq!(s.record(&ib, "aspm", "B").unwrap().unwrap()["cost"], 5);
        assert!(s.record(&ia, "aspm", "B").unwrap().is_none(), "and not on both");
        assert_eq!(s.managed(&ia).unwrap().unwrap().owner.as_deref(), Some("ops"));
    }
}
