//! RECONCILIATION RULES the estate sets for itself: when two assets are one
//! (IDENTIFY), and whose word counts for a field (PRECEDENCE).
//!
//! An IDENTIFY rule names keys; two assets that share a value for EVERY key
//! of one rule are one asset ([`crate::AsumStore::merge_by_rules`]).
//! Without rules of its own the estate has the one rule `serial`.
//! A rule may hold for one CLASS only (both assets of that class) and has a
//! PRIORITY (the lower, the earlier; 100 when not given): of two assets,
//! the first rule by priority for which both hold a value of every key
//! decides — they are one when the values agree and two when they do not,
//! and a later rule is not asked (two servers with different serials stay
//! two even when they share a name).
//! `ignore` lists values that say nothing (the serial a board maker never
//! filled in): a key with such a value does not count.
//!
//! A PRECEDENCE rule orders the families that write a field
//! (`physical.place`, or `*` for every guarded one), the first the
//! strongest. Between two families it names, the stronger one's value
//! replaces the other's and the weaker one's is dropped — neither asks a
//! person. A family it does not name is treated as without the rule
//! ([`crate::guard`]: held back and asked) — unless the order names `*`,
//! which stands for every family it does not name.
//!
//! AUTHORITY ([`Rules::set_authority`]) is the short form of a precedence:
//! one source over every other one (`disc`, `*`). The source `manual` is
//! what people write: `set facet` without a family of its own (`asum`) and
//! a decided review (`review`).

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
    /// The class the rule holds for (both assets of it); empty = every class.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    /// The lower, the earlier the rule is asked.
    #[serde(default = "default_priority")]
    pub priority: u32,
}

/// The priority of a rule that names none.
pub const DEFAULT_PRIORITY: u32 = 100;

fn default_priority() -> u32 {
    DEFAULT_PRIORITY
}

/// What stands for every family a precedence order does not name.
pub const OTHERS: &str = "*";
/// The source that stands for what people write.
pub const MANUAL: &str = "manual";
/// The families of [`MANUAL`]: `set facet` without a family of its own,
/// and a decided review.
pub const MANUAL_FAMILIES: &[&str] = &["asum", crate::guard::REVIEW_FAMILY];

/// A family as a precedence order ranks it: the people's families are
/// [`MANUAL`], every other one under its name of today.
fn source_of(family: &str) -> &str {
    let f = crate::renamed_families::current(family);
    if MANUAL_FAMILIES.contains(&f) {
        MANUAL
    } else {
        f
    }
}

/// What the rules say of two assets.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// One asset, by the rule named.
    Same(String),
    /// Two assets: the rule named holds values on both sides that differ.
    Different(String),
    /// No rule holds values on both sides.
    Undecided,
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
    vec![Identify { name: "serial".into(), keys: vec!["serial".into()], class: String::new(), priority: DEFAULT_PRIORITY }]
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
            if r.keys.iter().collect::<BTreeSet<_>>().len() != r.keys.len() {
                return Err(format!("identify rule {}: name each key once", r.name));
            }
            if r.class != plain(&r.class) || r.class.contains(char::is_whitespace) {
                return Err(format!("identify rule {}: the class {:?} is a class code (lower case, no blanks)", r.name, r.class));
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
                return Err(format!("precedence {}: name at least two families (or one and *), each once", p.field));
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
        for r in self.ordered().into_iter().filter(|r| r.holds_for(a)) {
            let mut combos = vec![Vec::<String>::new()];
            for k in &r.keys {
                let vs = self.values(a, k);
                combos = combos.iter().flat_map(|c| vs.iter().map(move |v| [c.as_slice(), &[v.clone()]].concat())).collect();
            }
            out.extend(combos.into_iter().map(|c| if r.keys == ["serial"] { c.concat() } else { format!("{}: {}", r.name, c.join(" + ")) }));
        }
        out
    }

    /// The identify rules in the order they are asked: by priority, then
    /// as defined.
    pub fn ordered(&self) -> Vec<&Identify> {
        let mut v: Vec<&Identify> = self.identify.iter().collect();
        v.sort_by_key(|r| r.priority);
        v
    }

    /// Are `a` and `b` one asset? The first rule by priority that holds for
    /// both (their class) and finds a value of every key on both sides
    /// decides.
    pub fn verdict(&self, a: &Asset, b: &Asset) -> Verdict {
        for r in self.ordered() {
            if !(r.holds_for(a) && r.holds_for(b)) {
                continue;
            }
            let mut agree = true;
            let mut complete = true;
            for k in &r.keys {
                let (va, vb) = (self.values(a, k), self.values(b, k));
                if va.is_empty() || vb.is_empty() {
                    complete = false;
                    break;
                }
                if !va.iter().any(|x| vb.contains(x)) {
                    agree = false;
                }
            }
            if !complete {
                continue;
            }
            return if agree { Verdict::Same(r.name.clone()) } else { Verdict::Different(r.name.clone()) };
        }
        Verdict::Undecided
    }

    /// Put (or replace, by name) an identify rule; checked as a whole.
    pub fn define(&mut self, rule: Identify) -> Result<(), String> {
        let mut next = self.clone();
        match next.identify.iter_mut().find(|r| plain(&r.name) == plain(&rule.name)) {
            Some(r) => *r = rule,
            None => next.identify.push(rule),
        }
        next.check()?;
        *self = next;
        Ok(())
    }

    /// Take the identify rule `name` out; `false` when there is none.
    pub fn remove(&mut self, name: &str) -> bool {
        let n = self.identify.len();
        self.identify.retain(|r| plain(&r.name) != plain(name));
        self.identify.len() != n
    }

    /// The fields `facet` names: `physical.place` itself, `physical` every
    /// guarded field of the facet, `*` every guarded field.
    pub fn authority_fields(facet: &str) -> Result<Vec<String>, String> {
        let all: Vec<String> = crate::guard::GUARDED.iter().map(|(a, b)| format!("{a}.{b}")).collect();
        let f = plain(facet);
        if f == OTHERS {
            return Ok(vec![OTHERS.to_string()]);
        }
        let hit: Vec<String> = all.iter().filter(|x| **x == f || x.split('.').next() == Some(f.as_str())).cloned().collect();
        if hit.is_empty() {
            return Err(format!("{facet:?} names no field of the guard: a facet (physical), one of {}, or *", all.join(", ")));
        }
        Ok(hit)
    }

    /// Make `source` the authority for `facet` ([`Self::authority_fields`]):
    /// its value is kept over every other source's, and nobody is asked.
    /// `none` takes the authority away (the fields go back to the guard).
    /// Returns the fields changed.
    pub fn set_authority(&mut self, facet: &str, source: &str) -> Result<Vec<String>, String> {
        let fields = Self::authority_fields(facet)?;
        let src = plain(source);
        if src.is_empty() || !src.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Err(format!("{source:?} is no source: a family (disc, asim, aspm), manual, or none"));
        }
        let mut next = self.clone();
        next.precedence.retain(|p| !fields.contains(&p.field));
        if src != "none" {
            for f in &fields {
                next.precedence.push(Precedence { field: f.clone(), order: vec![source_of(&src).to_string(), OTHERS.to_string()] });
            }
        }
        next.check()?;
        *self = next;
        Ok(fields)
    }

    /// The authority of a field: the first source of its order when the
    /// order ends in `*` (one source over every other one).
    pub fn authority(&self, field: &str) -> Option<&str> {
        let o = self.order(field)?;
        (o.len() == 2 && o[1] == OTHERS).then(|| o[0].as_str())
    }

    /// The strongest of `families` for `field` and its rank; `None` when
    /// the rules do not rank any of them.
    pub(crate) fn strongest<'a>(&self, field: &str, families: &'a [String]) -> Option<(usize, &'a str)> {
        let order = self.order(field)?;
        families.iter().filter_map(|f| self.rank(order, f).map(|r| (r, f.as_str()))).min()
    }

    fn rank(&self, order: &[String], family: &str) -> Option<usize> {
        let s = source_of(family);
        order.iter().position(|o| source_of(o) == s).or_else(|| order.iter().position(|o| o == OTHERS))
    }

    /// The order for a field: its own rule, else the one for `*`.
    fn order(&self, field: &str) -> Option<&[String]> {
        let of = |f: &str| self.precedence.iter().find(|p| p.field == f).map(|p| p.order.as_slice());
        of(field).or_else(|| of("*"))
    }

    /// Whose value counts: `Some(true)` = the feeder's, `Some(false)` = the
    /// stored one, `None` = the rules do not say. A feeder is as strong as
    /// its strongest family, a stored value as the strongest that wrote it.
    pub fn feeder_wins(&self, field: &str, feeder: &[String], stored_by: &[String]) -> Option<bool> {
        let order = self.order(field)?;
        // a rule may name a family as it was called when the rule was
        // written ([`crate::renamed_families`]); `*` ranks every other one
        let rank = |fs: &[String]| fs.iter().filter_map(|f| self.rank(order, f)).min();
        let (f, s) = (rank(feeder)?, rank(stored_by)?);
        (f != s).then_some(f < s)
    }
}

impl Identify {
    /// A rule of `keys` for every class at the default priority.
    pub fn new(name: impl Into<String>, keys: &[&str]) -> Self {
        Identify { name: name.into(), keys: keys.iter().map(|k| k.to_string()).collect(), class: String::new(), priority: DEFAULT_PRIORITY }
    }

    /// Does the rule hold for an asset of `a`'s class?
    pub fn holds_for(&self, a: &Asset) -> bool {
        self.class.is_empty() || plain(&a.class_code()) == self.class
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
        Identify::new(name, keys)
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

    // tests: define identification-rule, delete identification-rule, list identification-rule
    #[test]
    fn rules_are_defined_replaced_ordered_and_deleted_by_name() {
        let mut r = Rules::default();
        assert_eq!(r.ordered().iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["serial"]);
        let mut nic = rule("nic", &["mac", "name"]);
        nic.priority = 10;
        r.define(nic.clone()).unwrap();
        assert_eq!(r.ordered()[0].name, "nic", "the lower priority is asked first");
        nic.keys = vec!["mac".into()];
        r.define(Identify { name: "NIC".into(), ..nic.clone() }).unwrap();
        assert_eq!((r.identify.len(), r.ordered()[0].keys.clone()), (2, vec!["mac".to_string()]), "a rule of the same name is replaced");
        assert!(r.define(rule("weak", &["model", "place"])).is_err());
        assert!(r.define(Identify { class: "Printer Room".into(), ..rule("c", &["mac"]) }).is_err(), "a class is a code");
        assert!(r.define(rule("twice", &["mac", "mac"])).is_err());
        assert_eq!(r.identify.len(), 2, "a refused rule changes nothing");
        assert!(r.remove("nic") && !r.remove("nic"));
        assert!(r.remove("serial") && r.identify.is_empty());
        // a stored rule set without class and priority reads with the defaults
        let old: Rules = serde_json::from_value(serde_json::json!({ "identify": [{ "name": "m", "keys": ["mac"] }] })).unwrap();
        assert_eq!((old.identify[0].class.as_str(), old.identify[0].priority), ("", DEFAULT_PRIORITY));
    }

    // tests: set authority
    #[test]
    fn an_authority_is_one_source_over_every_other_one() {
        let mut r = Rules::default();
        assert_eq!(r.set_authority("physical", "disc").unwrap().len(), crate::guard::GUARDED.len());
        assert_eq!(r.authority("physical.place"), Some("disc"));
        let (d, a, p) = (vec!["disc".to_string()], vec!["aspm".to_string()], vec!["plnt".to_string()]);
        assert_eq!(r.feeder_wins("physical.place", &d, &a), Some(true));
        assert_eq!(r.feeder_wins("physical.place", &a, &d), Some(false));
        assert_eq!(r.feeder_wins("physical.place", &a, &p), None, "two others: the guard asks");
        r.set_authority("physical.place", "manual").unwrap();
        assert_eq!(r.authority("physical.place"), Some("manual"));
        assert_eq!(r.feeder_wins("physical.place", &["review".to_string()], &d), Some(true), "a decided review is a person's word");
        assert_eq!(r.feeder_wins("physical.place", &d, &["asum".to_string()]), Some(false));
        assert_eq!(r.authority("physical.model"), Some("disc"), "the other fields keep theirs");
        r.set_authority("physical.place", "none").unwrap();
        assert_eq!(r.authority("physical.place"), None);
        assert!(r.set_authority("physical.colour", "disc").is_err());
        assert!(r.set_authority("compute", "disc").is_err(), "no field of the guard");
        assert!(r.set_authority("*", "Disc Team").is_err());
        r.set_authority("*", "asim").unwrap();
        assert_eq!(r.authority("physical.place"), Some("asim"), "* holds for a field without a rule of its own");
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
