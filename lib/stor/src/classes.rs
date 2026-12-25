//! The estate's own classes: a class the estate defines beside the
//! built-in catalogue, with the facets it expects and the attributes of
//! its own an asset of the class carries (a medical device's UDI, a
//! controller's safety class, a device's network zone).
//!
//! A class is a register document (`uasm.documents`, kind `class`); an
//! asset's attribute values are its record `attributes`/`values`
//! (`uasm.records`), each write an `attributes-set` event.
//! A required attribute an asset of the class lacks is a gap, beside the
//! facets the class expects.
//! A built-in class code is not redefined: what an estate class may take
//! away from a built-in one is the USER's ruling (asum analysis §4.2.3).

use chrono::{DateTime, Utc};
use ifas_entity::{builtin_classes, Asset, AssetId, FacetKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AsumError, AsumResult, AsumStore};

const KIND: &str = "class";
const DISCIPLINE: &str = "attributes";
const VALUES: &str = "values";

/// The value types an attribute may have.
pub const TYPES: [&str; 4] = ["text", "number", "bool", "date"];

/// One attribute of an estate class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attribute {
    pub name: String,
    /// `text` · `number` · `bool` · `date` (YYYY-MM-DD)
    #[serde(default = "text")]
    pub kind: String,
    /// A required attribute an asset lacks is a gap.
    #[serde(default)]
    pub required: bool,
}

fn text() -> String {
    "text".into()
}

impl Attribute {
    /// `name[:type][:required]` — `udi:text:required`, `zone`, `dose:number`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut parts = spec.trim().split(':').map(str::trim);
        let name = parts.next().unwrap_or_default().to_string();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err(format!("{spec}: an attribute name is letters, digits, - and _"));
        }
        let mut a = Attribute { name, kind: text(), required: false };
        for p in parts {
            match p {
                "required" => a.required = true,
                "optional" | "" => {}
                t if TYPES.contains(&t) => a.kind = t.to_string(),
                other => return Err(format!("{spec}: {other} is no type ({}) and not `required`", TYPES.join(", "))),
            }
        }
        Ok(a)
    }

    /// Does `v` fit the attribute's type? Returns the value as stored.
    pub fn check(&self, v: &Value) -> Result<Value, String> {
        let bad = || format!("{}: {v} is no {}", self.name, self.kind);
        match self.kind.as_str() {
            "number" => match v {
                Value::Number(_) => Ok(v.clone()),
                Value::String(s) => s.trim().parse::<f64>().map(|n| serde_json::json!(n)).map_err(|_| bad()),
                _ => Err(bad()),
            },
            "bool" => match v {
                Value::Bool(_) => Ok(v.clone()),
                Value::String(s) if s == "true" || s == "false" => Ok(Value::Bool(s == "true")),
                _ => Err(bad()),
            },
            "date" => match v.as_str().map(|s| chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")) {
                Some(Ok(d)) => Ok(Value::String(d.to_string())),
                _ => Err(bad()),
            },
            _ => match v {
                Value::String(_) => Ok(v.clone()),
                Value::Number(_) | Value::Bool(_) => Ok(Value::String(v.to_string())),
                _ => Err(bad()),
            },
        }
    }
}

/// A class: built in, or defined by the estate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Class {
    pub code: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub expects: Vec<FacetKind>,
    #[serde(default)]
    pub attributes: Vec<Attribute>,
    /// `builtin` · `estate`
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined_at: Option<DateTime<Utc>>,
}

/// What an asset lacks of what its class expects.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Lacks {
    pub facets: Vec<FacetKind>,
    pub attributes: Vec<String>,
    /// The manufacturer and model the physical facet names and the model
    /// catalogue does not know; empty = known, or no catalogue.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unknown_model: String,
}

impl Lacks {
    pub fn is_empty(&self) -> bool {
        self.facets.is_empty() && self.attributes.is_empty() && self.unknown_model.is_empty()
    }
}

fn is_code(c: &str) -> bool {
    !c.is_empty() && c.chars().all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '-')
}

impl AsumStore {
    /// Every class: the built-in catalogue, then the estate's own, by code.
    pub fn all_classes(&self) -> AsumResult<Vec<Class>> {
        let mut out: Vec<Class> = builtin_classes()
            .into_iter()
            .map(|c| Class { code: c.code, title: c.title, expects: c.expects, attributes: Vec::new(), origin: "builtin".into(), defined_by: None, defined_at: None })
            .collect();
        let mut own: Vec<Class> = self.documents_of(KIND)?;
        own.sort_by(|a, b| a.code.cmp(&b.code));
        out.extend(own);
        Ok(out)
    }

    /// The class `code`: the estate's own, else the built-in one.
    pub fn class(&self, code: &str) -> AsumResult<Option<Class>> {
        if let Some(c) = self.document::<Class>(KIND, code)? {
            return Ok(Some(c));
        }
        Ok(self.all_classes()?.into_iter().find(|c| c.code == code && c.origin == "builtin"))
    }

    /// Define (or redefine) an estate class. A built-in code is refused;
    /// so is a bad code or a facet, attribute or type that is not one.
    pub fn define_class(&self, code: &str, title: &str, expects: Vec<FacetKind>, attributes: Vec<Attribute>) -> AsumResult<(Class, bool)> {
        let code = code.trim();
        if !is_code(code) {
            return Err(AsumError::Refused(format!("{code:?} is no class code (lower-case letters, digits and -)")));
        }
        if builtin_classes().iter().any(|c| c.code == code) {
            return Err(AsumError::Refused(format!("{code} is a built-in class; an estate class has a code of its own")));
        }
        let mut seen = std::collections::BTreeSet::new();
        for a in &attributes {
            if !seen.insert(a.name.clone()) {
                return Err(AsumError::Refused(format!("the attribute {} is named twice", a.name)));
            }
        }
        let existed = self.document::<Class>(KIND, code)?.is_some();
        let by = self.writer.lock().by.clone();
        let mut expects = expects;
        expects.dedup();
        let c = Class {
            code: code.to_string(),
            title: if title.trim().is_empty() { code.to_string() } else { title.trim().to_string() },
            expects,
            attributes,
            origin: "estate".into(),
            defined_by: by,
            defined_at: Some(Utc::now()),
        };
        self.put_document(KIND, code, &c)?;
        Ok((c, existed))
    }

    /// Delete an estate class. Refused for a built-in class and while an
    /// asset is of the class. Returns false when there is none.
    pub fn delete_class(&self, code: &str) -> AsumResult<bool> {
        use ifas_entity::store::AssetStore;
        if builtin_classes().iter().any(|c| c.code == code) {
            return Err(AsumError::Refused(format!("{code} is a built-in class and is not deleted")));
        }
        if self.document::<Class>(KIND, code)?.is_none() {
            return Ok(false);
        }
        let n = self.all_assets()?.iter().filter(|a| a.class_code() == code).count();
        if n > 0 {
            return Err(AsumError::Refused(format!("{n} asset(s) are of the class {code}; give them another class first")));
        }
        self.delete_document(KIND, code)?;
        Ok(true)
    }

    /// The attribute values of asset `id` (an empty object when none).
    pub fn attributes(&self, id: &AssetId) -> AsumResult<Value> {
        Ok(self.record(id, DISCIPLINE, VALUES)?.unwrap_or_else(|| serde_json::json!({})))
    }

    /// Set attribute values of asset `id`, each checked against its
    /// class: an attribute the class does not name, or a value that is
    /// not of its type, is refused and nothing is written. Appends an
    /// `attributes-set` event. All or nothing.
    pub fn set_attributes(&self, id: &AssetId, values: &serde_json::Map<String, Value>) -> AsumResult<Value> {
        self.staged(true, |v| v.set_attributes_in(id, values))
    }

    pub(crate) fn set_attributes_in(&self, id: &AssetId, values: &serde_json::Map<String, Value>) -> AsumResult<Value> {
        let asset = self.read_asset(id)?.ok_or_else(|| AsumError::NotFound(id.to_hex()))?;
        let code = asset.class_code();
        let class = self.class(&code)?.filter(|c| !c.attributes.is_empty()).ok_or_else(|| {
            AsumError::Refused(format!("the class {code} names no attributes; `aoex asum define class` gives it some"))
        })?;
        let mut have = self.attributes(id)?;
        let mut set = serde_json::Map::new();
        for (k, v) in values {
            let a = class.attributes.iter().find(|a| &a.name == k).ok_or_else(|| {
                AsumError::Refused(format!("the class {code} has no attribute {k} (it has: {})", class.attributes.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")))
            })?;
            let checked = a.check(v).map_err(AsumError::Refused)?;
            set.insert(k.clone(), checked.clone());
            have[k.as_str()] = checked;
        }
        self.put_record(id, DISCIPLINE, VALUES, &have)?;
        self.append_event(id, "attributes-set", serde_json::json!({ "set": set }))?;
        Ok(have)
    }

    /// What `asset` lacks of what its class expects: facets and required
    /// attributes; `None` for a class nobody defined.
    pub fn lacks(&self, asset: &Asset) -> AsumResult<Option<Lacks>> {
        let unknown_model = match self.asset_model(asset)? {
            Some((label, None)) => label,
            _ => String::new(),
        };
        let Some(class) = self.class(&asset.class_code())? else {
            // a class nobody defined expects nothing; an unknown model is still one
            return Ok((!unknown_model.is_empty()).then(|| Lacks { unknown_model, ..Default::default() }));
        };
        let facets = class.expects.iter().copied().filter(|f| !asset.has_facet(*f)).collect();
        let mut attributes = Vec::new();
        if class.attributes.iter().any(|a| a.required) {
            let have = self.attributes(&asset.id)?;
            for a in class.attributes.iter().filter(|a| a.required) {
                let missing = match have.get(&a.name) {
                    None | Some(Value::Null) => true,
                    Some(Value::String(s)) => s.trim().is_empty(),
                    _ => false,
                };
                if missing {
                    attributes.push(a.name.clone());
                }
            }
        }
        Ok(Some(Lacks { facets, attributes, unknown_model }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;

    #[test]
    fn attribute_specs_parse_and_values_are_typed() {
        let a = Attribute::parse("udi:text:required").unwrap();
        assert_eq!((a.name.as_str(), a.kind.as_str(), a.required), ("udi", "text", true));
        assert_eq!(Attribute::parse("zone").unwrap().kind, "text");
        assert!(Attribute::parse("dose:litre").is_err());
        assert!(Attribute::parse("bad name").is_err());
        let n = Attribute::parse("dose:number").unwrap();
        assert_eq!(n.check(&serde_json::json!("2.5")).unwrap(), serde_json::json!(2.5));
        assert!(n.check(&serde_json::json!("much")).is_err());
        let d = Attribute::parse("due:date").unwrap();
        assert!(d.check(&serde_json::json!("2027-02-30")).is_err());
        assert_eq!(d.check(&serde_json::json!("2027-02-03")).unwrap(), serde_json::json!("2027-02-03"));
    }

    // tests: classes, define class, delete class, set attributes

    #[test]
    fn an_estate_class_stands_beside_the_builtin_ones_and_its_required_attributes_are_gaps() {
        let s = store();
        assert!(s.define_class("pump", "", vec![], vec![]).is_err(), "a built-in code is not redefined");
        assert!(s.define_class("Infusion Pump", "", vec![], vec![]).is_err(), "a bad code");
        let (c, existed) = s
            .define_class(
                "infusion-pump",
                "Infusion pump",
                vec![FacetKind::Physical, FacetKind::Connectivity],
                vec![Attribute::parse("udi:text:required").unwrap(), Attribute::parse("safety-class:text").unwrap()],
            )
            .unwrap();
        assert!(!existed);
        assert_eq!(c.origin, "estate");
        let all = s.all_classes().unwrap();
        assert!(all.iter().any(|c| c.code == "pump" && c.origin == "builtin"));
        assert!(all.iter().any(|c| c.code == "infusion-pump" && c.origin == "estate"));
        let mut a = thing("IP-1");
        a.class = "infusion-pump".into();
        let id = a.id;
        s.put_asset(a).unwrap();
        let lacks = s.lacks(&s.get_asset(&id).unwrap().unwrap()).unwrap().unwrap();
        assert_eq!(lacks.facets, [FacetKind::Physical, FacetKind::Connectivity]);
        assert_eq!(lacks.attributes, ["udi"]);
        // an attribute the class does not name, or a value of the wrong type, is refused
        let mut m = serde_json::Map::new();
        m.insert("colour".into(), serde_json::json!("red"));
        assert!(s.set_attributes(&id, &m).is_err());
        let mut m = serde_json::Map::new();
        m.insert("udi".into(), serde_json::json!("(01)04012345678901"));
        let v = s.set_attributes(&id, &m).unwrap();
        assert_eq!(v["udi"], "(01)04012345678901");
        assert!(s.lacks(&s.get_asset(&id).unwrap().unwrap()).unwrap().unwrap().attributes.is_empty());
        assert_eq!(s.events(&id).unwrap().last().unwrap().what, "attributes-set");
        // a class an asset holds is not deleted; an unused one is
        assert!(s.delete_class("infusion-pump").is_err());
        s.define_class("plc", "Controller", vec![FacetKind::Compute], vec![]).unwrap();
        assert!(s.delete_class("plc").unwrap());
        assert!(!s.delete_class("plc").unwrap());
        assert!(s.delete_class("pump").is_err());
    }
}
