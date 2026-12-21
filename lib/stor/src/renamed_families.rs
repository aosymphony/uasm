//! FAMILIES THAT CHANGED THEIR NAME — and what the register still holds under
//! the old one.
//!
//! The register keeps who said what: a facet's evidence, a field's writer
//! record and the estate's precedence rules name FAMILIES. A family that was
//! renamed is the same writer: every name read from the register is taken
//! as the family's name of today ([`current`]), so a feeder still owns what
//! it wrote under its old name, and a rule naming the old name still orders
//! it. Nothing stored is rewritten (the event log is never edited).
//!
//! This file names the old names on purpose; the fleet's rename sweep
//! leaves it alone.

/// Old name → the family's name today.
pub const RENAMED: &[(&str, &str)] = &[
    // the parts of the suite icts (user 2026-12-16); icas and ifas with their names of today
    ("icas", "asim"),
    ("icsv", "icsm"),
    ("ifas", "asfm"),
    ("ifsv", "icsf"),
    ("iclc", "iclm"),
    // the asset families and the estate inventory (user 2026-12-20)
    ("pasm", "aspm"),
    ("uasm", "asum"),
    ("icam", "asim"),
    ("icaf", "asfm"),
    ("sprm", "asrm"),
    ("invt", "estm"),
];

/// The family's name today.
pub fn current(family: &str) -> &str {
    RENAMED.iter().find(|(old, _)| *old == family).map_or(family, |(_, new)| new)
}

/// The names a family had before (a record or a register code written
/// under one of them is the family's).
pub fn old_names(family: &str) -> impl Iterator<Item = &'static str> + '_ {
    RENAMED.iter().filter(move |(_, new)| *new == family).map(|(old, _)| *old)
}

/// The family's name today and, after it, the names it had before.
pub fn names(family: &str) -> Vec<&str> {
    let now = current(family);
    let mut all = vec![now];
    for old in old_names(now) {
        all.push(old);
    }
    all
}

/// [`current`], owned.
pub fn current_owned(family: &str) -> String {
    current(family).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_name_reads_as_the_name_of_today_and_any_other_as_itself() {
        assert_eq!(current("icas"), "asim");
        assert_eq!(current("ifsv"), "icsf");
        assert_eq!((current("icam"), current("asim")), ("asim", "asim"));
        assert_eq!((current("pasm"), current("aspm"), current("plnt")), ("aspm", "aspm", "plnt"));
        assert_eq!(old_names("asim").collect::<Vec<_>>(), ["icas", "icam"]);
        assert_eq!(old_names("icam").count() + old_names("plnt").count(), 0);
        for (old, new) in RENAMED {
            assert_ne!(old, new);
            assert!(!RENAMED.iter().any(|(o, _)| o == new), "{new} is renamed again: name the last name");
        }
    }

    use crate::guard::WRITER_DISCIPLINE;
    use crate::rules::{Precedence, Rules};
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{Asset, FacetEvidence, Facets, Physical};

    fn placed(family: &str, place: &str) -> Asset {
        let mut a = thing("R1");
        a.facets = Facets { physical: Some(Physical { place: place.into(), evidence: vec![FacetEvidence::new(family, 0.9)], ..Default::default() }), ..Default::default() };
        a
    }

    /// A register written before the rename: the place is icas's (its
    /// evidence and its writer record say "icas"). asim — the same family —
    /// moves the asset: its own value, replaced, nobody is asked. Another
    /// family's place is still held back.
    #[test]
    fn a_renamed_feeder_still_owns_what_it_wrote_under_its_old_name() {
        for writer_record in [true, false] {
            let s = store();
            let id = placed("icas", "rack 1").id;
            let place = || s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().place;
            s.put_asset(placed("icas", "rack 1")).unwrap();
            if !writer_record {
                s.delete_record(&id, WRITER_DISCIPLINE, "physical.place").unwrap(); // a register from before writer records: the evidence decides
            }
            s.put_asset(placed("asim", "rack 2")).unwrap();
            assert_eq!(place(), "rack 2", "writer record: {writer_record}");
            assert!(s.reviews(true).unwrap().is_empty(), "nobody is asked (writer record: {writer_record})");
            s.put_asset(placed("aspm", "hall 9")).unwrap();
            assert_eq!((place().as_str(), s.reviews(false).unwrap().len()), ("rack 2", 1), "another family is still asked about");
        }
    }

    /// The estate's precedence rule was written with the old name: it still
    /// orders the family under its name of today.
    #[test]
    fn a_precedence_rule_naming_the_old_name_still_orders_the_family() {
        let s = store();
        s.set_rules(&Rules { precedence: vec![Precedence { field: "physical.place".into(), order: vec!["icas".into(), "aspm".into()] }], ..Default::default() }).unwrap();
        let id = placed("aspm", "hall 1").id;
        let place = || s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().place;
        s.put_asset(placed("aspm", "hall 1")).unwrap();
        s.put_asset(placed("asim", "rack 7")).unwrap();
        assert_eq!(place(), "rack 7", "the rule's icas is asim: the stronger one");
        s.put_asset(placed("aspm", "hall 2")).unwrap();
        assert_eq!(place(), "rack 7");
        assert!(s.reviews(true).unwrap().is_empty(), "nobody is asked");
    }

    /// A register written before the rename holds a record and a register
    /// code under the old name: both are found under the name of today, the
    /// record is listed once, and its next write leaves one record.
    #[test]
    fn a_record_and_a_code_written_under_the_old_name_are_the_familys() {
        use ifas_entity::IdentityKey;
        let s = store();
        let mut a = thing("R9");
        a.add_alias(IdentityKey::Code { namespace: "pasm".into(), code: "PMP-9".into() });
        let id = a.id;
        s.put_asset(a).unwrap();
        let old_key = { let mut k = id.0.to_vec(); k.extend_from_slice(b"pasm\0PMP-9"); k };
        s.wait(s.kv.put(&s.records, &old_key, br#"{"owner":"CC-1"}"#)).unwrap();
        assert_eq!(s.by_code("aspm", "PMP-9").unwrap().unwrap().id, id);
        assert_eq!(s.by_code("pasm", "PMP-9").unwrap().unwrap().id, id);
        assert_eq!(s.record(&id, "aspm", "PMP-9").unwrap().unwrap()["owner"], "CC-1");
        assert_eq!(s.records_of("aspm").unwrap().len(), 1);
        assert_eq!(s.records_on(&id).unwrap()[0].0, "aspm");
        s.put_record(&id, "aspm", "PMP-9", &serde_json::json!({"owner": "CC-2"})).unwrap();
        assert_eq!(s.records_of("aspm").unwrap().len(), 1, "the old record is this one");
        assert_eq!(s.record(&id, "pasm", "PMP-9").unwrap().unwrap()["owner"], "CC-2");
        assert!(s.delete_record(&id, "aspm", "PMP-9").unwrap() && s.records_on(&id).unwrap().is_empty());
    }
}
