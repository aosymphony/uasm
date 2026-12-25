//! Queries over the register: a filter over every field of an asset, the
//! register as of a past moment, and what changed between two moments.
//!
//! A filter is `PATH OP VALUE`: `physical.manufacturer=Siemens`,
//! `software.firmware<2.4`, `name~pump`, `attributes.udi!=`. The path is
//! read in the asset's JSON (`name`, `class`, `tags`, `facets.<facet>.<key>`
//! — the facet name alone may lead: `physical.place`) or in its class
//! attributes (`attributes.<name>`). OP is `=`, `!=`, `<`, `<=`, `>`, `>=`
//! or `~` (contains). Text compares without case; two numbers as numbers;
//! two dotted versions (`2.10`, `2.4`) part by part. A list matches when
//! one of its values does. A path the asset does not have matches only
//! `!=`.
//!
//! The past is read from the log: every event keeps the asset as it left
//! it ([`crate::events`]), so the register as of a moment is each asset's
//! state at its last event up to that moment.

use std::cmp::Ordering;

use chrono::{DateTime, Utc};
use ifas_entity::store::AssetStore;
use ifas_entity::{Asset, AssetResult, FacetKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::events::differing_fields;
use crate::AsumStore;

/// One `PATH OP VALUE` filter.
#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub path: Vec<String>,
    pub op: Op,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Contains,
}

impl Filter {
    pub fn parse(text: &str) -> Result<Filter, String> {
        // the two-character operators first
        for (sym, op) in [("!=", Op::Ne), ("<=", Op::Le), (">=", Op::Ge), ("=", Op::Eq), ("<", Op::Lt), (">", Op::Gt), ("~", Op::Contains)] {
            if let Some(i) = text.find(sym) {
                let (p, v) = (text[..i].trim(), text[i + sym.len()..].trim());
                if p.is_empty() {
                    return Err(format!("{text}: name the field before {sym}"));
                }
                let mut path: Vec<String> = p.split('.').map(|x| x.trim().to_string()).collect();
                if path.iter().any(|x| x.is_empty()) {
                    return Err(format!("{text}: {p} is no field path"));
                }
                if FacetKind::parse(&path[0]).is_some() {
                    path.insert(0, "facets".into());
                }
                return Ok(Filter { path, op, value: v.to_string() });
            }
        }
        Err(format!("{text}: a filter is FIELD=VALUE, FIELD!=VALUE, FIELD<VALUE, FIELD<=VALUE, FIELD>VALUE, FIELD>=VALUE or FIELD~TEXT"))
    }

    /// Does the asset's view match?
    pub fn matches(&self, view: &Value) -> bool {
        let mut cur = view;
        for seg in &self.path {
            match cur.get(seg.as_str()) {
                Some(v) => cur = v,
                None => return self.op == Op::Ne,
            }
        }
        match cur {
            Value::Array(items) => {
                if self.op == Op::Ne {
                    items.iter().all(|x| self.one(x))
                } else {
                    items.iter().any(|x| self.one(x))
                }
            }
            Value::Null => self.op == Op::Ne && !self.value.is_empty(),
            v => self.one(v),
        }
    }

    fn one(&self, v: &Value) -> bool {
        let have = match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if self.op == Op::Contains {
            return have.to_lowercase().contains(&self.value.to_lowercase());
        }
        let ord = compare(&have, &self.value);
        match self.op {
            Op::Eq => ord == Ordering::Equal,
            Op::Ne => ord != Ordering::Equal,
            Op::Lt => ord == Ordering::Less,
            Op::Le => ord != Ordering::Greater,
            Op::Gt => ord == Ordering::Greater,
            Op::Ge => ord != Ordering::Less,
            Op::Contains => unreachable!(),
        }
    }
}

fn version(s: &str) -> Option<Vec<u64>> {
    let parts: Vec<&str> = s.trim().trim_start_matches(['v', 'V']).split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    parts.iter().map(|p| p.parse::<u64>().ok()).collect()
}

/// Two values in the order the filter reads them.
pub fn compare(a: &str, b: &str) -> Ordering {
    if let (Some(x), Some(y)) = (version(a), version(b)) {
        return x.cmp(&y);
    }
    if let (Ok(x), Ok(y)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        return x.partial_cmp(&y).unwrap_or(Ordering::Equal);
    }
    a.trim().to_lowercase().cmp(&b.trim().to_lowercase())
}

/// The asset as a filter reads it: its JSON with its class attributes.
pub fn view(a: &Asset, attributes: &Value) -> Value {
    let mut v = serde_json::to_value(a).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.insert("id".into(), Value::String(a.id.to_hex()));
        o.insert("class".into(), Value::String(a.class_code()));
        o.insert("attributes".into(), attributes.clone());
    }
    v
}

/// What changed in the register between two moments.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RegisterDiff {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    /// In the register at `to`, not at `from`.
    pub added: Vec<DiffRow>,
    /// In the register at `from`, not at `to` (retired, merged away).
    pub removed: Vec<DiffRow>,
    /// In both, with the fields that differ.
    pub changed: Vec<DiffRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffRow {
    pub id: String,
    pub name: String,
    pub class: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

fn diff_row(a: &Asset, fields: Vec<String>) -> DiffRow {
    DiffRow { id: a.id.to_hex(), name: a.name.clone(), class: a.class_code(), fields }
}

impl AsumStore {
    /// The register as of `at`: every asset's state at its last event up
    /// to `at` that left it in the register. An asset whose events up to
    /// then were written before the log kept states is not answered.
    pub fn register_at(&self, at: DateTime<Utc>) -> AssetResult<Vec<Asset>> {
        let mut out = Vec::new();
        for id in self.logged_ids()? {
            let events = self.events(&id)?;
            let Some(last) = events.iter().filter(|e| e.at <= at).max_by(|a, b| a.at.cmp(&b.at).then(a.seq.cmp(&b.seq))) else { continue };
            if let Some(Some(a)) = self.state_at(&id, last.seq)? {
                out.push(a);
            }
        }
        out.sort_by(|a, b| a.id.0.cmp(&b.id.0));
        Ok(out)
    }

    /// What changed in the register between `from` and `to`.
    pub fn register_diff(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> AssetResult<RegisterDiff> {
        let before = self.register_at(from)?;
        let after = self.register_at(to)?;
        let mut d = RegisterDiff { from, to, ..Default::default() };
        for a in &after {
            match before.iter().find(|b| b.id == a.id) {
                None => d.added.push(diff_row(a, Vec::new())),
                Some(b) => {
                    let f = differing_fields(b, a);
                    if !f.is_empty() {
                        d.changed.push(diff_row(a, f));
                    }
                }
            }
        }
        for b in before.iter().filter(|b| !after.iter().any(|a| a.id == b.id)) {
            d.removed.push(diff_row(b, Vec::new()));
        }
        Ok(d)
    }

    /// The assets of today, or of a past moment, that every filter matches.
    pub fn query_at(&self, filters: &[Filter], at: Option<DateTime<Utc>>) -> AssetResult<Vec<Asset>> {
        let assets = match at {
            Some(t) => self.register_at(t)?,
            None => self.all_assets()?,
        };
        let mut out = Vec::new();
        for a in assets {
            if filters.is_empty() {
                out.push(a);
                continue;
            }
            let attrs = self.attributes(&a.id).map_err(crate::backend)?;
            let v = view(&a, &attrs);
            if filters.iter().all(|f| f.matches(&v)) {
                out.push(a);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::FacetEvidence;

    #[test]
    fn filters_read_every_field_and_compare_numbers_and_versions() {
        assert!(Filter::parse("=x").is_err());
        assert!(Filter::parse("name").is_err());
        let f = Filter::parse("physical.manufacturer=Siemens").unwrap();
        assert_eq!(f.path, ["facets", "physical", "manufacturer"]);
        let v = serde_json::json!({ "name": "CT scanner", "tags": ["zone=a", "x"],
            "facets": { "physical": { "manufacturer": "siemens", "mass_kg": 1200.0 }, "software": { "firmware": "2.10" } },
            "attributes": { "udi": "U-1" } });
        assert!(f.matches(&v), "text without case");
        assert!(Filter::parse("software.firmware>2.4").unwrap().matches(&v), "2.10 is later than 2.4");
        assert!(!Filter::parse("software.firmware<2.4").unwrap().matches(&v));
        assert!(Filter::parse("physical.mass_kg>=1000").unwrap().matches(&v));
        assert!(Filter::parse("name~scan").unwrap().matches(&v));
        assert!(Filter::parse("tags=zone=a").unwrap().matches(&v), "a list matches by one value");
        assert!(Filter::parse("attributes.udi=U-1").unwrap().matches(&v));
        assert!(Filter::parse("physical.place!=hall 2").unwrap().matches(&v), "a missing field is unequal");
        assert!(!Filter::parse("physical.place=hall 2").unwrap().matches(&v));
    }

    #[test]
    fn the_register_as_of_a_moment_and_the_change_between_two() {
        let s = store();
        let a = host("q1.example.com", "q1");
        let id = a.id;
        s.put_asset(a).unwrap();
        let t1 = Utc::now();
        std::thread::sleep(std::time::Duration::from_millis(20));
        s.set_facet(&id, FacetKind::Data, serde_json::json!({ "classification": "secret" }), FacetEvidence::new("asum", 1.0)).unwrap();
        let b = host("q2.example.com", "q2");
        let bid = b.id;
        s.put_asset(b).unwrap();
        let t2 = Utc::now();
        assert_eq!(s.register_at(t1).unwrap().len(), 1);
        assert!(s.register_at(t1).unwrap()[0].facets.data.is_none(), "as it was then");
        assert_eq!(s.register_at(t2).unwrap().len(), 2);
        let f = vec![Filter::parse("data.classification=secret").unwrap()];
        assert_eq!(s.query_at(&f, None).unwrap().len(), 1);
        assert_eq!(s.query_at(&f, Some(t1)).unwrap().len(), 0);
        let d = s.register_diff(t1, t2).unwrap();
        assert_eq!(d.added.iter().map(|r| r.id.clone()).collect::<Vec<_>>(), [bid.to_hex()]);
        assert_eq!(d.changed.len(), 1);
        assert_eq!(d.changed[0].fields, ["facets"]);
        assert!(d.removed.is_empty());
        std::thread::sleep(std::time::Duration::from_millis(20));
        s.delete_asset(&bid).unwrap();
        let d = s.register_diff(t2, Utc::now()).unwrap();
        assert_eq!(d.removed.len(), 1, "a retired asset left the register");
    }
}
