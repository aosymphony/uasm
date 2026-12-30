//! WHAT A PERSON SAID OF AN ASSET STAYS: its name and its class.
//!
//! Discovery names an asset by what it reads (a host name, an SNMP name) and
//! classes it by what it answers. A person gives it the name everybody
//! knows, and its class. A later sighting must not take these back.
//!
//! A person's word is an entry with a `Manual` sighting (an entry by hand, a
//! register's import) or `set class`. The register keeps, per asset, which
//! of the two a person gave (its own document, kind `by-hand`); a record
//! from before that note was kept counts as a person's when its first
//! sighting is `Manual`: it was entered by hand.

use ifas_entity::{Asset, AssetId, AssetResult, DiscoverySource};
use serde::{Deserialize, Serialize};

use crate::AsumStore;

const KIND: &str = "by-hand";

/// Which of an asset's name and class a person gave.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ByHand {
    #[serde(default)]
    pub name: bool,
    #[serde(default)]
    pub class: bool,
}

/// Is `a` a person's entry, not what a discovery saw?
pub(crate) fn says(a: &Asset) -> bool {
    a.provenance.iter().any(|p| p.source == DiscoverySource::Manual)
}

impl AsumStore {
    pub(crate) fn by_hand(&self, a: &Asset) -> AssetResult<ByHand> {
        if let Some(b) = self.document::<ByHand>(KIND, &a.id.to_hex())? {
            return Ok(b);
        }
        let entered = a.provenance.first().is_some_and(|p| p.source == DiscoverySource::Manual);
        Ok(ByHand { name: entered, class: entered && !a.class.is_empty() })
    }

    /// A person gave the name, the class, or both.
    pub(crate) fn note_by_hand(&self, id: &AssetId, name: bool, class: bool) -> AssetResult<()> {
        let had = match self.read_asset(id)? {
            Some(a) => self.by_hand(&a)?,
            None => ByHand::default(),
        };
        self.put_document(KIND, &id.to_hex(), &ByHand { name: had.name || name, class: had.class || class })
    }

    pub(crate) fn forget_by_hand(&self, id: &AssetId) -> AssetResult<()> {
        self.delete_document(KIND, &id.to_hex())
    }

    /// A merge keeps the primary's name; its class is the secondary's word
    /// only where the primary had none (`class_of_secondary`).
    pub(crate) fn merge_by_hand(&self, primary: &AssetId, secondary: &AssetId, class_of_secondary: bool) -> AssetResult<()> {
        if let (true, Some(s)) = (class_of_secondary, self.read_asset(secondary)?) {
            if self.by_hand(&s)?.class {
                self.note_by_hand(primary, false, true)?;
            }
        }
        self.forget_by_hand(secondary)
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{Asset, DiscoverySource, Fabric, IdentityKey, ProvenanceRecord, Relationship, RelationshipKind};

    use crate::testutil::*;

    fn by_hand(mut a: Asset) -> Asset {
        a.provenance = vec![ProvenanceRecord::new(DiscoverySource::Manual, Fabric::Unknown, 1.0, "a person")];
        a
    }

    // tests: list, show
    #[test]
    fn a_name_and_a_class_a_person_gave_outlive_the_next_discovery() {
        let s = store();
        let seen = host("db01.example.com", "db01.example.com").with_class("server");
        let id = seen.id;
        s.put_asset(seen.clone()).unwrap();
        // discovery alone: its newer word counts
        s.put_asset(host("db01.example.com", "db01")).unwrap();
        assert_eq!(s.get_asset(&id).unwrap().unwrap().name, "db01");
        // a person names it and classes it
        s.put_asset(by_hand(host("db01.example.com", "Payroll database"))).unwrap();
        s.set_class(&id, "database-server").unwrap();
        s.put_asset(seen).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert_eq!((a.name.as_str(), a.class.as_str()), ("Payroll database", "database-server"));
        // and the person changes it again
        s.put_asset(by_hand(host("db01.example.com", "Payroll DB"))).unwrap();
        assert_eq!(s.get_asset(&id).unwrap().unwrap().name, "Payroll DB");
    }

    // tests: list, show
    #[test]
    fn an_older_sighting_changes_neither_name_nor_class() {
        let s = store();
        let mut old = host("h1.example.com", "the old name").with_class("old");
        old.provenance[0].observed_at -= Duration::days(30);
        let new = host("h1.example.com", "the new name").with_class("new");
        let id = new.id;
        s.put_asset(new).unwrap();
        s.put_asset(old).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert_eq!((a.name.as_str(), a.class.as_str()), ("the new name", "new"));
    }

    // tests: merge assets
    #[test]
    fn a_merged_asset_does_not_come_back_with_the_next_discovery() {
        let s = store();
        let (a, b, c) = (host("m1.example.com", "m1"), host("m2.example.com", "m2"), host("m3.example.com", "m3"));
        let (ia, ib, ic) = (a.id, b.id, c.id);
        for x in [a, b.clone(), c] {
            s.put_asset(x).unwrap();
        }
        s.merge_into(&ia, &ib).unwrap();
        // the same discovery again, with a relation of the merged asset
        let rel = Relationship::new(ib, ic, RelationshipKind::HostedOn, sighting());
        s.ingest(vec![b], vec![rel]).unwrap();
        assert!(s.get_asset(&ib).unwrap().is_none(), "one machine, one asset");
        assert_eq!(s.stats().unwrap().asset_count, 2);
        let one = s.get_asset(&ia).unwrap().unwrap();
        assert_eq!(one.name, "m1", "the merged record's name does not come through");
        assert!(one.aliases.contains(&IdentityKey::Fqdn { name: "m2.example.com".into() }));
        assert_eq!(s.relationships_from(&ia).unwrap().len(), 1, "the relation is the asset's that stayed");
        // a split makes it an asset of its own again, and it stays one
        s.split(&ia, &["fqdn:m2.example.com".into()], true).unwrap();
        s.put_asset(host("m2.example.com", "m2")).unwrap();
        assert!(s.get_asset(&ib).unwrap().is_some());
        assert_eq!(s.stats().unwrap().asset_count, 3);
    }
}
