//! The hardware model catalogue: manufacturers with the names they go by,
//! and models with their specifications.
//!
//! A manufacturer (`uasm.documents`, kind `manufacturer`) is one name and
//! its aliases (`HPE`, `Hewlett Packard Enterprise`, `hp`); a model (kind
//! `model`) is a manufacturer's model with its part number and its
//! specifications (a JSON object — the NetBox device-type library's files
//! read as they are: height, depth, weight, interfaces, power ports …).
//! A name is compared without case, blanks or punctuation, and through
//! the aliases, so `Siemens Healthineers` and `siemens-healthineers` are
//! one.
//! THE CATALOGUE IS SHARED AS FILES: a model goes out as the device-type
//! file it came in as ([`Model::device_type`]) — the form the data-centre
//! model library (`aoex asim dc model import`) and this catalogue's own
//! import both read, so one catalogue feeds the other.
//! Once the catalogue holds a model, an asset whose physical facet names
//! a manufacturer and a model the catalogue does not know has a gap: the
//! model is unknown.

use chrono::{DateTime, Utc};
use ifas_entity::{Asset, AssetResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AsumError, AsumResult, AsumStore};

const MAKERS: &str = "manufacturer";
const MODELS: &str = "model";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manufacturer {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// The manufacturer's name in the catalogue.
    pub manufacturer: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub part_number: String,
    /// The specifications, as given.
    #[serde(default)]
    pub specs: Value,
    /// Where it was read (a file), empty = by hand.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub defined_at: DateTime<Utc>,
}

/// A name as names compare: lower case, letters and digits only.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A name as a file name and a library key: lower case, letters and
/// digits, every run of anything else one dash.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

impl Model {
    /// The model as a device-type file of the NetBox library: where it
    /// goes below the export folder (`<Manufacturer>/<slug>.yaml`, the
    /// library's layout) and its content — `manufacturer`, `model`,
    /// `slug`, `part_number` and the specifications as they were given.
    /// A slug the specifications carry is kept; else it is made of the
    /// manufacturer and the model.
    pub fn device_type(&self) -> (String, Value) {
        let given = self.specs.get("slug").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && !s.contains('/') && !s.starts_with('.'));
        let key = given.map(str::to_string).unwrap_or_else(|| slug(&format!("{} {}", self.manufacturer, self.model)));
        let mut o = serde_json::Map::new();
        o.insert("manufacturer".into(), Value::String(self.manufacturer.clone()));
        o.insert("model".into(), Value::String(self.model.clone()));
        o.insert("slug".into(), Value::String(key.clone()));
        if !self.part_number.is_empty() {
            o.insert("part_number".into(), Value::String(self.part_number.clone()));
        }
        if let Some(specs) = self.specs.as_object() {
            for (k, v) in specs {
                if !o.contains_key(k) {
                    o.insert(k.clone(), v.clone());
                }
            }
        }
        let folder: String = self.manufacturer.trim().chars().map(|c| if c == '/' || c == '\\' { '-' } else { c }).collect();
        (format!("{folder}/{key}.yaml"), Value::Object(o))
    }
}

fn model_id(maker: &str, model: &str) -> String {
    format!("{}/{}", norm(maker), norm(model))
}

impl AsumStore {
    /// Define (or redefine) a manufacturer and its aliases. An alias that
    /// another manufacturer goes by is refused.
    pub fn define_manufacturer(&self, name: &str, aliases: Vec<String>) -> AsumResult<Manufacturer> {
        let name = name.trim();
        if norm(name).is_empty() {
            return Err(AsumError::Refused("a manufacturer has a name".into()));
        }
        let aliases: Vec<String> = aliases.into_iter().map(|a| a.trim().to_string()).filter(|a| !norm(a).is_empty()).collect();
        for m in self.manufacturers()?.iter().filter(|m| norm(&m.name) != norm(name)) {
            for a in std::iter::once(name.to_string()).chain(aliases.iter().cloned()) {
                if norm(&m.name) == norm(&a) || m.aliases.iter().any(|x| norm(x) == norm(&a)) {
                    return Err(AsumError::Refused(format!("{a} is a name of {}", m.name)));
                }
            }
        }
        let m = Manufacturer { name: name.to_string(), aliases };
        self.put_document(MAKERS, &norm(name), &m)?;
        Ok(m)
    }

    pub fn manufacturers(&self) -> AssetResult<Vec<Manufacturer>> {
        self.documents_of(MAKERS)
    }

    /// The catalogue's name of a manufacturer, by its name or an alias;
    /// the name as given when the catalogue does not know it.
    pub fn manufacturer_name(&self, given: &str) -> AssetResult<String> {
        let g = norm(given);
        Ok(self
            .manufacturers()?
            .into_iter()
            .find(|m| norm(&m.name) == g || m.aliases.iter().any(|a| norm(a) == g))
            .map(|m| m.name)
            .unwrap_or_else(|| given.trim().to_string()))
    }

    /// Define (or redefine) a model. Its manufacturer is entered in the
    /// catalogue when it is not there; returns the model and whether it
    /// was there.
    pub fn define_model(&self, maker: &str, model: &str, part_number: &str, specs: Value, source: &str) -> AsumResult<(Model, bool)> {
        if norm(maker).is_empty() || norm(model).is_empty() {
            return Err(AsumError::Refused("a model has a manufacturer and a name".into()));
        }
        if !(specs.is_object() || specs.is_null()) {
            return Err(AsumError::Refused("the specifications are a JSON object".into()));
        }
        let maker = self.manufacturer_name(maker)?;
        if self.document::<Manufacturer>(MAKERS, &norm(&maker))?.is_none() {
            self.put_document(MAKERS, &norm(&maker), &Manufacturer { name: maker.clone(), aliases: Vec::new() })?;
        }
        let id = model_id(&maker, model);
        let existed = self.document::<Model>(MODELS, &id)?.is_some();
        let m = Model {
            manufacturer: maker,
            model: model.trim().to_string(),
            part_number: part_number.trim().to_string(),
            specs: if specs.is_null() { serde_json::json!({}) } else { specs },
            source: source.to_string(),
            defined_at: Utc::now(),
        };
        self.put_document(MODELS, &id, &m)?;
        Ok((m, existed))
    }

    pub fn models(&self) -> AssetResult<Vec<Model>> {
        self.documents_of(MODELS)
    }

    /// The catalogue's model of `maker` and `model` (aliases followed).
    pub fn model_of(&self, maker: &str, model: &str) -> AssetResult<Option<Model>> {
        let maker = self.manufacturer_name(maker)?;
        self.document(MODELS, &model_id(&maker, model))
    }

    /// The model an asset's physical facet names, and whether the
    /// catalogue knows it: `None` when the facet names none or the
    /// catalogue is empty.
    pub fn asset_model(&self, a: &Asset) -> AssetResult<Option<(String, Option<Model>)>> {
        let Some(p) = a.facets.physical.as_ref() else { return Ok(None) };
        if p.model.trim().is_empty() {
            return Ok(None);
        }
        if self.models()?.is_empty() {
            return Ok(None);
        }
        let label = format!("{} {}", p.manufacturer.trim(), p.model.trim()).trim().to_string();
        Ok(Some((label, self.model_of(&p.manufacturer, &p.model)?)))
    }
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{FacetEvidence, FacetKind};

    // tests: models, define manufacturer, define model, import models

    #[test]
    fn manufacturers_go_by_their_aliases_and_models_by_them() {
        let s = store();
        s.define_manufacturer("Hewlett Packard Enterprise", vec!["HPE".into(), "hp".into()]).unwrap();
        assert!(s.define_manufacturer("HP Inc", vec!["HP".into()]).is_err(), "an alias another goes by");
        assert_eq!(s.manufacturer_name("hpe").unwrap(), "Hewlett Packard Enterprise");
        assert_eq!(s.manufacturer_name("Dell").unwrap(), "Dell");
        let (m, existed) = s.define_model("HPE", "ProLiant DL380 Gen11", "P52534-B21", serde_json::json!({ "u_height": 2 }), "").unwrap();
        assert!(!existed);
        assert_eq!(m.manufacturer, "Hewlett Packard Enterprise");
        assert_eq!(s.model_of("hewlett-packard-enterprise", "proliant dl380 gen11").unwrap().unwrap().specs["u_height"], 2);
        assert!(s.define_model("", "x", "", serde_json::Value::Null, "").is_err());
        assert!(s.define_model("x", "y", "", serde_json::json!([1]), "").is_err());
        // an asset of a model the catalogue does not know has a gap
        let a = host("srv.example.com", "srv");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.set_facet(&id, FacetKind::Physical, serde_json::json!({ "manufacturer": "HP", "model": "ProLiant DL360 Gen10" }), FacetEvidence::new("asum", 1.0)).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert!(s.asset_model(&a).unwrap().unwrap().1.is_none());
        assert_eq!(s.lacks(&a).unwrap().unwrap().unknown_model, "HP ProLiant DL360 Gen10");
        s.define_model("hp", "ProLiant DL360 Gen10", "", serde_json::Value::Null, "").unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert!(s.lacks(&a).unwrap().unwrap().unknown_model.is_empty());
    }

    // tests: export models
    #[test]
    fn a_model_goes_out_as_the_device_type_file_it_came_in_as() {
        let s = store();
        s.define_manufacturer("Hewlett Packard Enterprise", vec!["HPE".into()]).unwrap();
        // as the import reads a library file: the three names taken out, the rest the specifications
        let specs = serde_json::json!({ "slug": "hpe-proliant-dl380-gen11", "u_height": 2, "is_full_depth": true, "power-ports": [{ "name": "PSU1", "maximum_draw": 800 }] });
        let (m, _) = s.define_model("HPE", "ProLiant DL380 Gen11", "P52534-B21", specs.clone(), "hpe-dl380-gen11.yaml").unwrap();
        let (path, v) = m.device_type();
        assert_eq!(path, "Hewlett Packard Enterprise/hpe-proliant-dl380-gen11.yaml");
        assert_eq!(v["manufacturer"], "Hewlett Packard Enterprise", "the catalogue's name, not the alias");
        assert_eq!((v["model"].as_str(), v["part_number"].as_str(), v["u_height"].as_u64()), (Some("ProLiant DL380 Gen11"), Some("P52534-B21"), Some(2)));
        assert_eq!(v["power-ports"], specs["power-ports"]);
        // read back as the import reads it, the model is the same one
        let mut o = v.as_object().unwrap().clone();
        let take = |o: &mut serde_json::Map<String, serde_json::Value>, k: &str| o.remove(k).unwrap().as_str().unwrap().to_string();
        let (maker, model, part) = (take(&mut o, "manufacturer"), take(&mut o, "model"), take(&mut o, "part_number"));
        let (again, existed) = s.define_model(&maker, &model, &part, serde_json::Value::Object(o), "").unwrap();
        assert!(existed, "the same model, not a second one");
        assert_eq!((again.specs, s.models().unwrap().len()), (specs, 1));
        // a model defined by hand has no slug and no part number: the slug is made, the part number left out
        let (m, _) = s.define_model("Dell Inc.", "PowerEdge R760 / xs", "", serde_json::Value::Null, "").unwrap();
        let (path, v) = m.device_type();
        assert_eq!(path, "Dell Inc./dell-inc-poweredge-r760-xs.yaml");
        assert!(v.get("part_number").is_none() && v["slug"] == "dell-inc-poweredge-r760-xs");
        // a slug that would leave the folder is not taken
        let (m, _) = s.define_model("A/B", "x", "", serde_json::json!({ "slug": "../../etc" }), "").unwrap();
        assert_eq!(m.device_type().0, "A-B/a-b-x.yaml");
        assert_eq!((super::slug("  HPE -- DL380+ "), super::slug("///")), ("hpe-dl380".to_string(), String::new()));
    }
}
