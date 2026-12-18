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
    // the parts of the suite icts (user 2026-12-16)
    ("icas", "icam"),
    ("icsv", "icsm"),
    ("ifas", "icaf"),
    ("ifsv", "icsf"),
    ("iclc", "iclm"),
];

/// The family's name today.
pub fn current(family: &str) -> &str {
    RENAMED.iter().find(|(old, _)| *old == family).map_or(family, |(_, new)| new)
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
        assert_eq!(current("icas"), "icam");
        assert_eq!(current("ifsv"), "icsf");
        assert_eq!(current("icam"), "icam");
        assert_eq!(current("pasm"), "pasm");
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
    /// evidence and its writer record say "icas"). icam — the same family —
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
            s.put_asset(placed("icam", "rack 2")).unwrap();
            assert_eq!(place(), "rack 2", "writer record: {writer_record}");
            assert!(s.reviews(true).unwrap().is_empty(), "nobody is asked (writer record: {writer_record})");
            s.put_asset(placed("pasm", "hall 9")).unwrap();
            assert_eq!((place().as_str(), s.reviews(false).unwrap().len()), ("rack 2", 1), "another family is still asked about");
        }
    }

    /// The estate's precedence rule was written with the old name: it still
    /// orders the family under its name of today.
    #[test]
    fn a_precedence_rule_naming_the_old_name_still_orders_the_family() {
        let s = store();
        s.set_rules(&Rules { precedence: vec![Precedence { field: "physical.place".into(), order: vec!["icas".into(), "pasm".into()] }], ..Default::default() }).unwrap();
        let id = placed("pasm", "hall 1").id;
        let place = || s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().place;
        s.put_asset(placed("pasm", "hall 1")).unwrap();
        s.put_asset(placed("icam", "rack 7")).unwrap();
        assert_eq!(place(), "rack 7", "the rule's icas is icam: the stronger one");
        s.put_asset(placed("pasm", "hall 2")).unwrap();
        assert_eq!(place(), "rack 7");
        assert!(s.reviews(true).unwrap().is_empty(), "nobody is asked");
    }
}
