//! RECONCILIATION: the estate's rules applied to the whole register at
//! once.
//!
//! [`AsumStore::reconcile`] does two things in one write transaction:
//!
//! 1. it unites the assets the identify rules make one ([`crate::rules`],
//!    as [`AsumStore::merge_by_rules`] does) — but where two of them hold
//!    different values of a guarded field ([`crate::guard::GUARDED`]),
//!    the value of the source the precedence ranks first is kept, not the
//!    older asset's; the dropped value is named in the group's
//!    `authority` lines and an [`AUTHORITY_EVENT`] on the kept asset;
//! 2. it decides every open review the precedence now decides: the
//!    incoming value is taken when its source is the stronger one, the
//!    stored one kept when it is; a review the rules do not decide stays
//!    open for a person.
//!
//! A dry run computes exactly the same on a staging view and writes
//! nothing.

use std::collections::BTreeSet;

use ifas_entity::store::AssetStore;
use ifas_entity::{Asset, FacetEvidence, FacetKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::guard::{evidence_of, facet_json, families, same_value, Review, DECIDED_EVENT, GUARDED, LEGACY_REVIEW_DISCIPLINE, REVIEW_DISCIPLINE};
use crate::merge::{groups, MergeGroup};
use crate::rules::Rules;
use crate::{backend, AsumResult, AsumStore};

/// The event a value an authority kept appends to the asset.
pub const AUTHORITY_EVENT: &str = "authority-decided";

/// One field an authority decided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    /// The asset (hex id) and its name.
    pub asset: String,
    pub name: String,
    /// `<facet>.<field>`.
    pub field: String,
    /// The value kept and the source it is from.
    pub kept: Value,
    pub kept_from: String,
    /// The value dropped and the source it was from.
    pub dropped: Value,
    pub dropped_from: String,
    /// `merge` (two assets became one) or `review` (an open review).
    pub how: String,
}

/// What a reconciliation did (or, dry, would do).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reconciliation {
    pub dry_run: bool,
    /// The assets united, as `merge` reports them.
    pub groups: Vec<MergeGroup>,
    /// Every field an authority decided.
    pub decided: Vec<Decision>,
    /// The reviews the rules do not decide: still a person's.
    pub open_reviews: usize,
}

/// A member's value of one guarded field, with whose word it is.
struct Said {
    value: Value,
    writers: Vec<String>,
    evidence: Vec<FacetEvidence>,
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

fn names(fs: &[String]) -> String {
    fs.join("+")
}

impl AsumStore {
    /// Reconcile the register by the estate's rules (see the module doc).
    /// `dry_run` = compute everything, write nothing.
    pub fn reconcile(&self, dry_run: bool) -> AsumResult<Reconciliation> {
        let mut r = self.staged(!dry_run, |v| v.reconcile_in())?;
        r.dry_run = dry_run;
        Ok(r)
    }

    fn said(&self, a: &Asset, facet: &str, field: &str) -> AsumResult<Option<Said>> {
        let f = facet_json(a, facet)?;
        let value = f.get(field).cloned().unwrap_or(Value::Null);
        if is_empty(&value) {
            return Ok(None);
        }
        let writers = self.writers(&a.id, &format!("{facet}.{field}"), &value, &families(&f))?;
        Ok(Some(Said { value, writers, evidence: evidence_of(&f) }))
    }

    /// The evidence a value the rules kept is written with: the strongest
    /// of its writers for the field, with its own confidence and source.
    fn evidence_for(rules: &Rules, key: &str, writers: &[String], ev: &[FacetEvidence]) -> FacetEvidence {
        let family = rules.strongest(key, writers).map(|(_, f)| f.to_string()).or_else(|| writers.first().cloned()).unwrap_or_else(|| "asum".into());
        let own = ev.iter().filter(|e| crate::renamed_families::current(&e.family) == crate::renamed_families::current(&family));
        let confidence = own.clone().map(|e| e.confidence).fold(0.0_f32, f32::max);
        let source = own.map(|e| e.source.clone()).find(|s| !s.is_empty()).unwrap_or_default();
        FacetEvidence::new(family, if confidence > 0.0 { confidence } else { 1.0 }).with_source(source)
    }

    fn reconcile_in(&self) -> AsumResult<Reconciliation> {
        let rules = self.rules()?;
        let mut out = Reconciliation::default();
        // 1. the assets that are one, the authority deciding their fields
        for (serial, rule, group) in groups(&rules, &self.all_assets()?) {
            let primary = group[0].clone();
            let mut wins: Vec<(String, Said, Said)> = Vec::new();
            for (facet, field) in GUARDED {
                let key = format!("{facet}.{field}");
                let Some(first) = self.said(&primary, facet, field)? else { continue };
                let mut best: Option<Said> = None;
                for m in &group[1..] {
                    let Some(s) = self.said(m, facet, field)? else { continue };
                    let cur = best.as_ref().unwrap_or(&first);
                    if !same_value(field, &cur.value, &s.value) && rules.feeder_wins(&key, &s.writers, &cur.writers) == Some(true) {
                        best = Some(s);
                    }
                }
                if let Some(b) = best {
                    wins.push((key, b, first));
                }
            }
            let mut absorbed = Vec::new();
            let mut conflicts = Vec::new();
            for sec in &group[1..] {
                let (_, mut cs) = self.merge_into(&primary.id, &sec.id)?;
                absorbed.push(sec.id.to_hex());
                conflicts.append(&mut cs);
            }
            let mut authority = Vec::new();
            for (key, b, first) in wins {
                let (facet, field) = key.split_once('.').unwrap_or((key.as_str(), ""));
                let kind = FacetKind::parse(facet).ok_or_else(|| backend(format!("{facet} is no facet")))?;
                let mut values = serde_json::Map::new();
                values.insert(field.to_string(), b.value.clone());
                self.set_facet_in(&primary.id, kind, Value::Object(values), Self::evidence_for(&rules, &key, &b.writers, &b.evidence))?;
                conflicts.retain(|c| !c.starts_with(&format!("{key}:")));
                let line = format!("{key}: {} ({}) kept, {} ({}) dropped", b.value, names(&b.writers), first.value, names(&first.writers));
                let d = Decision {
                    asset: primary.id.to_hex(),
                    name: primary.name.clone(),
                    field: key.clone(),
                    kept: b.value.clone(),
                    kept_from: names(&b.writers),
                    dropped: first.value.clone(),
                    dropped_from: names(&first.writers),
                    how: "merge".into(),
                };
                self.append_event(&primary.id, AUTHORITY_EVENT, serde_json::to_value(&d).map_err(backend)?)?;
                authority.push(line);
                out.decided.push(d);
            }
            out.groups.push(MergeGroup {
                serial,
                primary: primary.id.to_hex(),
                primary_name: primary.name.clone(),
                absorbed,
                conflicts,
                rule,
                authority,
            });
        }
        // 2. the open reviews the precedence decides
        let by = self.writer.lock().by.clone().unwrap_or_else(|| "reconcile".into());
        let mut seen = BTreeSet::new();
        for d in [REVIEW_DISCIPLINE, LEGACY_REVIEW_DISCIPLINE] {
            for (id, key, v) in self.records_of(d)? {
                if !seen.insert((id, key.clone())) {
                    continue;
                }
                let Ok(mut r) = serde_json::from_value::<Review>(v) else { continue };
                if r.state != "open" {
                    continue;
                }
                let Some(asset) = self.read_asset(&id)? else { continue };
                let stored = facet_json(&asset, &r.facet)?.get(&r.field).cloned().unwrap_or(Value::Null);
                let stored_by = self.writers(&id, &key, &stored, &r.stored_by)?;
                let Some(take) = rules.feeder_wins(&key, &r.family, &stored_by) else {
                    out.open_reviews += 1;
                    continue;
                };
                let kind = FacetKind::parse(&r.facet).ok_or_else(|| backend(format!("{} is no facet", r.facet)))?;
                if take {
                    let mut values = serde_json::Map::new();
                    values.insert(r.field.clone(), r.discovered.clone());
                    let ev = Self::evidence_for(&rules, &key, &r.family, &[]);
                    let ev = FacetEvidence::new(ev.family, if r.confidence > 0.0 { r.confidence } else { 1.0 }).with_source(r.source.clone());
                    self.set_facet_in(&id, kind, Value::Object(values), ev)?;
                }
                let (kept, kept_from, dropped, dropped_from) = if take {
                    (r.discovered.clone(), names(&r.family), stored.clone(), names(&stored_by))
                } else {
                    (stored.clone(), names(&stored_by), r.discovered.clone(), names(&r.family))
                };
                r.state = if take { "taken" } else { "kept" }.into();
                r.decided_by = by.clone();
                let rv = serde_json::to_value(&r).map_err(backend)?;
                self.put_record(&id, REVIEW_DISCIPLINE, &key, &rv)?;
                self.delete_record(&id, LEGACY_REVIEW_DISCIPLINE, &key)?;
                self.append_event(&id, DECIDED_EVENT, rv)?;
                let d = Decision { asset: id.to_hex(), name: asset.name.clone(), field: key.clone(), kept, kept_from, dropped, dropped_from, how: "review".into() };
                self.append_event(&id, AUTHORITY_EVENT, serde_json::to_value(&d).map_err(backend)?)?;
                out.decided.push(d);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::{Identify, Rules};
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{Asset, FacetEvidence, Facets, IdentityKey, Physical};

    fn placed(a: Asset, family: &str, place: &str, serial: &str) -> Asset {
        let mut a = a;
        a.add_alias(IdentityKey::Serial { manufacturer: "x".into(), serial: serial.into() });
        a.facets = Facets { physical: Some(Physical { place: place.into(), serial: serial.into(), evidence: vec![FacetEvidence::new(family, 0.9).with_source(format!("{family}://feed"))], ..Default::default() }), ..Default::default() };
        a
    }

    // tests: reconcile, set authority
    #[test]
    fn two_sources_one_asset_and_the_authority_wins_the_place() {
        let s = store();
        let reg = placed(thing("CT-01"), "aspm", "radiology", "SN-9");
        let rid = reg.id;
        s.put_asset(reg).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.put_asset(placed(host("ct.example.com", "ct console"), "disc", "room 2", "SN-9")).unwrap();
        // without an authority: the older asset's place is kept, a conflict named
        let plain = s.reconcile(true).unwrap();
        assert_eq!(plain.groups.len(), 1);
        assert!(plain.decided.is_empty() && plain.groups[0].conflicts.iter().any(|c| c.starts_with("physical.place")), "{plain:?}");
        // discovery is the authority for the place
        let mut r = s.rules().unwrap();
        assert_eq!(r.set_authority("physical.place", "disc").unwrap(), ["physical.place"]);
        s.set_rules(&r).unwrap();
        assert_eq!(s.rules().unwrap().authority("physical.place"), Some("disc"));
        let dry = s.reconcile(true).unwrap();
        assert_eq!(dry.decided.len(), 1, "{dry:?}");
        assert_eq!((dry.decided[0].kept.as_str(), dry.decided[0].kept_from.as_str()), (Some("room 2"), "disc"));
        assert_eq!(dry.groups[0].rule, "serial");
        assert!(!dry.groups[0].conflicts.iter().any(|c| c.starts_with("physical.place")), "the authority decided it: {dry:?}");
        assert_eq!(s.stats().unwrap().asset_count, 2, "a dry run writes nothing");
        let real = s.reconcile(false).unwrap();
        assert_eq!((real.groups.len(), real.decided.len()), (1, 1));
        let one = s.get_asset(&rid).unwrap().unwrap();
        assert_eq!(one.facets.physical.unwrap().place, "room 2", "the authoritative source's place");
        assert!(s.history(&rid).unwrap().iter().any(|(_, e)| e.what == super::AUTHORITY_EVENT));
        assert!(s.reconcile(false).unwrap().groups.is_empty(), "nothing left to reconcile");
    }

    #[test]
    fn an_open_review_the_authority_decides_is_closed() {
        let s = store();
        let a = placed(thing("P1"), "aspm", "hall 1", "SN-1");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.put_asset(placed(thing("P1"), "disc", "rack 7", "SN-1")).unwrap();
        assert_eq!(s.reviews(false).unwrap().len(), 1, "the guard asked a person");
        let none = s.reconcile(false).unwrap();
        assert_eq!((none.decided.len(), none.open_reviews), (0, 1), "no rule, still a person's");
        let mut r = s.rules().unwrap();
        r.set_authority("physical", "disc").unwrap();
        s.set_rules(&r).unwrap();
        let dry = s.reconcile(true).unwrap();
        assert_eq!((dry.decided.len(), dry.decided[0].how.as_str()), (1, "review"));
        assert_eq!(s.reviews(false).unwrap().len(), 1, "a dry run decides nothing");
        s.reconcile(false).unwrap();
        assert!(s.reviews(false).unwrap().is_empty());
        assert_eq!(s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().place, "rack 7");
        // manual over discovery: a person's place stays
        let mut r = s.rules().unwrap();
        r.set_authority("physical.place", "manual").unwrap();
        s.set_rules(&r).unwrap();
        s.set_facet(&id, ifas_entity::FacetKind::Physical, serde_json::json!({ "place": "hall 3" }), FacetEvidence::new("asum", 1.0)).unwrap();
        s.put_asset(placed(thing("P1"), "disc", "rack 8", "SN-1")).unwrap();
        assert_eq!(s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().place, "hall 3", "the people's word counts");
        assert!(s.reviews(false).unwrap().is_empty(), "nobody is asked");
    }

    #[test]
    fn an_earlier_rule_whose_values_differ_keeps_two_assets_apart() {
        let s = store();
        let mut r = Rules { identify: vec![Identify::new("serial", &["serial"]), Identify::new("name", &["name"])], ..Default::default() };
        r.identify[1].priority = 200;
        s.set_rules(&r).unwrap();
        // the same name, two different serials: two machines
        s.put_asset(placed(host("n1.example.org", "node"), "disc", "", "SN-A")).unwrap();
        s.put_asset(placed(host("n2.example.org", "node"), "disc", "", "SN-B")).unwrap();
        assert!(s.reconcile(true).unwrap().groups.is_empty(), "the serial rule comes first and says two");
        // the name rule first: one
        r.identify[1].priority = 10;
        s.set_rules(&r).unwrap();
        let g = s.reconcile(true).unwrap().groups;
        assert_eq!((g.len(), g[0].rule.as_str()), (1, "name"), "{g:?}");
    }

    #[test]
    fn a_class_rule_holds_for_its_class_only() {
        let s = store();
        let mut r = Rules::default();
        let mut by_name = Identify::new("printers by name", &["name", "mac"]);
        by_name.class = "printer".into();
        r.define(by_name).unwrap();
        s.set_rules(&r).unwrap();
        let m = IdentityKey::Mac { address: "02:00:00:00:00:09".into() };
        for (fq, class) in [("p1.example.org", "printer"), ("p2.example.org", "printer"), ("s1.example.org", "server"), ("s2.example.org", "server")] {
            let mut a = host(fq, "same").with_class(class);
            a.add_alias(m.clone());
            s.put_asset(a).unwrap();
        }
        let g = s.reconcile(true).unwrap().groups;
        assert_eq!(g.len(), 1, "{g:?}");
        assert_eq!(g[0].rule, "printers by name");
    }
}
