//! RECONCILIATION RULES the estate sets for itself: when two assets are one
//! (IDENTIFY), and whose word counts for a field (PRECEDENCE).
//!
//! An IDENTIFY rule names keys; two assets that share a value for EVERY key
//! of one rule are one asset ([`crate::AsumStore::merge_by_rules`]).
//! Without rules of its own the estate has the one rule `serial`.
//! `ignore` lists values that say nothing (the serial a board maker never
//! filled in): a key with such a value does not count.
//!
//! A PRECEDENCE rule orders the families that write a field
//! (`physical.place`, or `*` for every guarded one), the first the
//! strongest. Between two families it names, the stronger one's value
//! replaces the other's and the weaker one's is dropped — neither asks a
//! person. A family it does not name is treated as without the rule
//! ([`crate::guard`]: held back and asked).

use std::collections::{BTreeMap, BTreeSet};

use ifas_entity::{Asset, IdentityKey};
use serde::{Deserialize, Serialize};

use crate::{AsumError, AsumResult, AsumStore};

const KIND: &str = "rules";
const ID: &str = "estate";

/// The keys an identify rule may name.
pub const KEYS: &[&str] = &["serial", "fqdn", "mac", "ip", "wwn", "guid", "cloud", "name", "class", "manufacturer", "model", "place"];
/// Keys many different assets share: one of them alone makes no rule.
const WEAK: &[&str] = &["class", "manufacturer", "model", "place"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identify {
    pub name: String,
    /// [`KEYS`]; all of them must agree.
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Precedence {
    /// `physical.place` …, or `*`.
    pub field: String,
    /// The families, the strongest first.
    pub order: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default = "serial_only")]
    pub identify: Vec<Identify>,
    #[serde(default)]
    pub ignore: Vec<String>,
    #[serde(default)]
    pub precedence: Vec<Precedence>,
}

fn serial_only() -> Vec<Identify> {
    vec![Identify { name: "serial".into(), keys: vec!["serial".into()] }]
}

impl Default for Rules {
    fn default() -> Self {
        Rules { identify: serial_only(), ignore: vec![], precedence: vec![] }
    }
}

fn plain(s: &str) -> String {
    s.trim().to_lowercase()
}

impl Rules {
    /// Why these rules cannot be used; `Ok` when they can.
    pub fn check(&self) -> Result<(), String> {
        let mut names = BTreeSet::new();
        for r in &self.identify {
            if r.name.trim().is_empty() || !names.insert(plain(&r.name)) {
                return Err(format!("identify rule {:?}: a name of its own is needed", r.name));
            }
            if let Some(k) = r.keys.iter().find(|k| !KEYS.contains(&k.as_str())) {
                return Err(format!("identify rule {}: {k:?} is no key — {}", r.name, KEYS.join(", ")));
            }
            if r.keys.iter().all(|k| WEAK.contains(&k.as_str())) {
                return Err(format!("identify rule {}: {} alone does not tell two assets apart", r.name, r.keys.join(" and ")));
            }
        }
        let mut fields = BTreeSet::new();
        for p in &self.precedence {
            let known = p.field == "*" || crate::guard::GUARDED.iter().any(|(a, b)| p.field == format!("{a}.{b}"));
            if !known || !fields.insert(&p.field) {
                let all: Vec<String> = crate::guard::GUARDED.iter().map(|(a, b)| format!("{a}.{b}")).collect();
                return Err(format!("precedence {:?}: one rule per field, of {} or *", p.field, all.join(", ")));
            }
            if p.order.len() < 2 || p.order.iter().collect::<BTreeSet<_>>().len() != p.order.len() {
                return Err(format!("precedence {}: name at least two families, each once", p.field));
            }
        }
        Ok(())
    }

    /// The values of one key of an asset, compared as the register does.
    fn values(&self, a: &Asset, key: &str) -> Vec<String> {
        let ids = || std::iter::once(&a.primary_identity).chain(a.aliases.iter());
        let p = a.facets.physical.as_ref();
        let body = |f: fn(&ifas_entity::Physical) -> &String| p.map(|p| plain(f(p))).into_iter().collect::<Vec<_>>();
        let ignored: BTreeSet<String> = self.ignore.iter().map(|v| plain(v)).collect();
        let said_nothing = |k: &IdentityKey| match k {
            IdentityKey::Serial { serial, .. } => ignored.contains(&plain(serial)),
            IdentityKey::Mac { address } => ignored.contains(&plain(address)),
            IdentityKey::Ip { address, .. } => ignored.contains(&plain(address)),
            IdentityKey::Fqdn { name } => ignored.contains(&plain(name)),
            _ => false,
        };
        let v: Vec<String> = match key {
            "name" => vec![plain(&a.name)],
            "class" => vec![plain(&a.class_code())],
            "manufacturer" => body(|p| &p.manufacturer),
            "model" => body(|p| &p.model),
            "place" => body(|p| &p.place),
            _ => ids()
                .filter(|k| {
                    matches!(
                        (key, k),
                        ("serial", IdentityKey::Serial { .. })
                            | ("fqdn", IdentityKey::Fqdn { .. })
                            | ("mac", IdentityKey::Mac { .. })
                            | ("ip", IdentityKey::Ip { .. })
                            | ("wwn", IdentityKey::Wwn { .. })
                            | ("guid", IdentityKey::Guid { .. })
                            | ("cloud", IdentityKey::CloudResource { .. })
                    )
                })
                .filter(|k| !said_nothing(k))
                .map(|k| k.canonical())
                .collect(),
        };
        v.into_iter().filter(|x| !x.is_empty() && !ignored.contains(x)).collect()
    }

    /// Everything that makes an asset the same as another one: one string
    /// per rule and combination of its values.
    pub(crate) fn marks(&self, a: &Asset) -> Vec<String> {
        let mut out = Vec::new();
        for r in &self.identify {
            let mut combos = vec![Vec::<String>::new()];
            for k in &r.keys {
                let vs = self.values(a, k);
                combos = combos.iter().flat_map(|c| vs.iter().map(move |v| [c.as_slice(), &[v.clone()]].concat())).collect();
            }
            out.extend(combos.into_iter().map(|c| if r.keys == ["serial"] { c.concat() } else { format!("{}: {}", r.name, c.join(" + ")) }));
        }
        out
    }

    /// The order for a field: its own rule, else the one for `*`.
    fn order(&self, field: &str) -> Option<&[String]> {
        let of = |f: &str| self.precedence.iter().find(|p| p.field == f).map(|p| p.order.as_slice());
        of(field).or_else(|| of("*"))
    }

    /// Whose value counts: `Some(true)` = the feeder's, `Some(false)` = the
    /// stored one, `None` = the rules do not say. A feeder is as strong as
    /// its strongest family, a stored value as the strongest that wrote it.
    pub(crate) fn feeder_wins(&self, field: &str, feeder: &[String], stored_by: &[String]) -> Option<bool> {
        let order = self.order(field)?;
        // a rule may name a family as it was called when the rule was written ([`crate::renamed_families`])
        let rank = |fs: &[String]| fs.iter().filter_map(|f| order.iter().position(|o| crate::renamed_families::current(o) == crate::renamed_families::current(f))).min();
        let (f, s) = (rank(feeder)?, rank(stored_by)?);
        (f != s).then_some(f < s)
    }
}

impl AsumStore {
    /// The estate's rules; without any, the one rule `serial`.
    pub fn rules(&self) -> AsumResult<Rules> {
        Ok(self.document(KIND, ID)?.unwrap_or_default())
    }

    /// Set (replace) the estate's rules.
    pub fn set_rules(&self, r: &Rules) -> AsumResult<()> {
        r.check().map_err(AsumError::Refused)?;
        Ok(self.put_document(KIND, ID, r)?)
    }
}

/// How often each mark is held, for a check of a new rule set against the
/// register: rule name or serial → assets.
pub fn shared_marks(rules: &Rules, assets: &[Asset]) -> BTreeMap<String, usize> {
    let mut n = BTreeMap::new();
    for a in assets {
        for m in rules.marks(a).into_iter().collect::<BTreeSet<_>>() {
            *n.entry(m).or_insert(0) += 1;
        }
    }
    n.retain(|_, c| *c > 1);
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{FacetEvidence, Facets, Physical};

    fn rule(name: &str, keys: &[&str]) -> Identify {
        Identify { name: name.into(), keys: keys.iter().map(|s| s.to_string()).collect() }
    }

    fn with(mut a: Asset, keys: Vec<IdentityKey>) -> Asset {
        for k in keys {
            a.add_alias(k);
        }
        a
    }

    fn mac(m: &str) -> IdentityKey {
        IdentityKey::Mac { address: m.into() }
    }

    fn sn(s: &str) -> IdentityKey {
        IdentityKey::Serial { manufacturer: "x".into(), serial: s.into() }
    }

    #[test]
    fn two_assets_are_one_when_every_key_of_a_rule_agrees() {
        let s = store();
        s.put_asset(with(host("a1.example.org", "web"), vec![mac("02:00:00:00:00:01")])).unwrap();
        s.put_asset(with(host("a2.example.org", "web"), vec![mac("02-00-00-00-00-01")])).unwrap();
        s.put_asset(with(host("a3.example.org", "db"), vec![mac("02:00:00:00:00:01")])).unwrap();
        assert!(s.merge_by_rules(true).unwrap().is_empty(), "no serial, no rule");
        s.set_rules(&Rules { identify: vec![rule("nic and name", &["mac", "name"])], ..Default::default() }).unwrap();
        let g = s.merge_by_rules(true).unwrap();
        assert_eq!((g.len(), g[0].absorbed.len()), (1, 1), "the db shares the address, not the name: {g:?}");
        assert!(g[0].serial.starts_with("nic and name: "), "{}", g[0].serial);
        assert_eq!(s.merge_by_rules(false).unwrap().len(), 1);
        assert_eq!(s.stats().unwrap().asset_count, 2);
        assert!(s.merge_by_rules(false).unwrap().is_empty());
    }

    #[test]
    fn a_serial_nobody_filled_in_joins_nothing() {
        let s = store();
        s.put_asset(with(host("b1.example.org", "b1"), vec![sn("Default string")])).unwrap();
        s.put_asset(with(host("b2.example.org", "b2"), vec![sn("Default string")])).unwrap();
        assert_eq!(s.merge_by_rules(true).unwrap().len(), 1);
        let r = Rules { ignore: vec!["default STRING".into()], ..Default::default() };
        assert_eq!(shared_marks(&Rules::default(), &s.all_assets().unwrap()).len(), 1);
        s.set_rules(&r).unwrap();
        assert!(s.merge_by_rules(true).unwrap().is_empty());
    }

    #[test]
    fn rules_that_would_join_strangers_or_mean_nothing_are_refused() {
        let s = store();
        for r in [
            Rules { identify: vec![rule("m", &["model", "manufacturer"])], ..Default::default() },
            Rules { identify: vec![rule("m", &[])], ..Default::default() },
            Rules { identify: vec![rule("m", &["colour"])], ..Default::default() },
            Rules { identify: vec![rule("m", &["mac"]), rule("M", &["ip"])], ..Default::default() },
            Rules { precedence: vec![Precedence { field: "physical.colour".into(), order: vec!["a".into(), "b".into()] }], ..Default::default() },
            Rules { precedence: vec![Precedence { field: "*".into(), order: vec!["a".into()] }], ..Default::default() },
        ] {
            assert!(matches!(s.set_rules(&r), Err(AsumError::Refused(_))), "{r:?}");
        }
        assert_eq!(s.rules().unwrap(), Rules::default());
    }

    fn placed(family: &str, place: &str) -> Asset {
        let mut a = thing("P");
        a.facets = Facets { physical: Some(Physical { place: place.into(), evidence: vec![FacetEvidence::new(family, 0.9)], ..Default::default() }), ..Default::default() };
        a
    }

    #[test]
    fn the_stronger_source_replaces_and_the_weaker_one_is_dropped_without_asking() {
        let s = store();
        s.set_rules(&Rules { precedence: vec![Precedence { field: "physical.place".into(), order: vec!["disc".into(), "aspm".into()] }], ..Default::default() }).unwrap();
        let id = placed("aspm", "hall 1").id;
        let place = || s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().place;
        s.put_asset(placed("aspm", "hall 1")).unwrap();
        s.put_asset(placed("disc", "rack 7")).unwrap();
        assert_eq!(place(), "rack 7", "discovery is the stronger one for the place");
        s.put_asset(placed("aspm", "hall 2")).unwrap();
        assert_eq!(place(), "rack 7");
        assert!(s.reviews(true).unwrap().is_empty(), "nobody is asked");
        s.put_asset(placed("plnt", "hall 3")).unwrap();
        assert_eq!((place().as_str(), s.reviews(false).unwrap().len()), ("rack 7", 1), "a family the rule does not name is asked about");
    }
}
