//! HOW MANY SIGHTINGS A RECORD KEEPS. A scan every few minutes adds one
//! sighting to each asset it sees, and a record is written whole: without a
//! limit every scan writes more than the one before it. Kept are the newest
//! [`kept`] sightings, and besides them what other decisions read:
//!
//! - the FIRST record: how the asset came into the register (by a person,
//!   by a source);
//! - every entry BY HAND;
//! - the newest sighting of EACH SOURCE and observer, however old: who else
//!   knows the asset.
//!
//! `first_seen` and `last_seen` are fields of their own and stay; what a
//! sighting changed is an event of the log and stays.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use ifas_entity::{DiscoverySource, ProvenanceRecord};

/// The setting `asum.sightings.kept`.
pub const KEPT: &str = "AO_ASUM_SIGHTINGS_KEPT";
/// Kept where the setting says nothing.
pub const KEPT_BY_DEFAULT: usize = 200;

/// The setting: the environment, else its line in the family's settings
/// file; no number, or 0, is the default. Read once per process.
pub fn kept() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let named = std::env::var(KEPT).ok().filter(|v| !v.trim().is_empty()).or_else(|| {
            let home = fndn_prim::place::home_given(&|k| std::env::var(k).ok())?;
            crate::env_file_value(&std::path::PathBuf::from(home).join(crate::SETTINGS_FILE), KEPT)
        });
        number(named.as_deref())
    })
}

fn number(v: Option<&str>) -> usize {
    v.and_then(|v| v.trim().parse().ok()).filter(|n| *n > 0).unwrap_or(KEPT_BY_DEFAULT)
}

/// Let go of the sightings beyond `keep` (module docs); the order stays.
pub(crate) fn limit(sightings: &mut Vec<ProvenanceRecord>, keep: usize) {
    if sightings.len() <= keep {
        return;
    }
    let mut newest: Vec<usize> = (0..sightings.len()).collect();
    // the newest first; of two at one moment the later written
    newest.sort_by_key(|i| std::cmp::Reverse((sightings[*i].observed_at, *i)));
    let mut stays: BTreeSet<usize> = newest.iter().take(keep).copied().collect();
    stays.insert(0);
    let mut known = BTreeSet::new();
    for i in newest {
        let s = &sightings[i];
        if s.source == DiscoverySource::Manual || known.insert((format!("{:?}", s.source), s.observer_id.clone())) {
            stays.insert(i);
        }
    }
    let mut i = 0;
    sightings.retain(|_| {
        i += 1;
        stays.contains(&(i - 1))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use ifas_entity::Fabric;

    fn seen(source: DiscoverySource, by: &str, days: i64) -> ProvenanceRecord {
        let mut p = ProvenanceRecord::new(source, Fabric::Unknown, 1.0, by);
        p.observed_at = Utc::now() - Duration::days(days);
        p
    }

    #[test]
    fn the_newest_the_first_the_hand_and_each_observer_stay() {
        let auto = || DiscoverySource::ActiveScan;
        let mut v = vec![seen(auto(), "node-1", 90), seen(DiscoverySource::Manual, "ann", 80), seen(auto(), "node-2", 70)];
        v.extend((1..=50).rev().map(|d| seen(auto(), "node-1", d)));
        let before = v.clone();
        limit(&mut v, 5);
        assert_eq!(v.len(), 8, "five newest, the first, the one by hand, node-2's");
        assert_eq!(v[0], before[0]);
        assert_eq!((v[1].observer_id.as_str(), v[2].observer_id.as_str()), ("ann", "node-2"));
        assert_eq!(v.last(), before.last());
        limit(&mut v, 5);
        assert_eq!(v.len(), 8, "the same again changes nothing");
        let mut few = before[..3].to_vec();
        limit(&mut few, 5);
        assert_eq!(few.len(), 3);
    }

    #[test]
    fn an_asset_seen_again_and_again_keeps_its_limit_in_the_register() {
        use crate::testutil::{host, store};
        use ifas_entity::store::AssetStore;
        let mut s = store();
        s.sightings_kept = 5;
        for minutes in (0..40).rev() {
            let mut a = host("web.example.org", "web");
            a.provenance[0].observed_at = Utc::now() - Duration::minutes(minutes);
            s.put_asset(a).unwrap();
        }
        let kept = s.get_asset(&host("web.example.org", "web").id).unwrap().unwrap().provenance;
        assert!((5..=6).contains(&kept.len()), "{}", kept.len());
    }

    #[test]
    fn a_setting_that_is_no_number_is_the_default() {
        assert_eq!(number(Some(" 12 ")), 12);
        for v in [None, Some("0"), Some("many"), Some("-3")] {
            assert_eq!(number(v), KEPT_BY_DEFAULT);
        }
    }
}
