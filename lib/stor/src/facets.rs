//! Facets and classes on the stored asset.
//!
//! A facet says what an asset is made of; a class names the facets it is
//! expected to have (the model is fndn's `ifas_entity::facet`).
//! Writing a facet merges the new values into the facet the asset has, or
//! adds the facet, and appends a `facet-set` event.
//! A facet the class expects and the asset lacks is a gap.

use ifas_entity::{builtin_classes, Asset, AssetClass, AssetId, FacetEvidence, FacetKind, Facets, IdentityKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{backend, AsumError, AsumResult, AsumStore};

/// An asset whose class expects facets it lacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetGap {
    pub id: String,
    pub name: String,
    pub class: String,
    pub missing: Vec<FacetKind>,
    /// The required attributes of an estate class the asset lacks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_attributes: Vec<String>,
    /// The model the catalogue does not know; empty = none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unknown_model: String,
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

fn same(path: &str, a: &Value, b: &Value) -> bool {
    if path.ends_with(".serial") {
        if let (Some(x), Some(y)) = (a.as_str(), b.as_str()) {
            let n = |s: &str| {
                s.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect::<String>()
            };
            return n(x) == n(y);
        }
    }
    a == b
}

/// Merge `patch` into `base`: objects key by key, `patch` winning where
/// both hold a value; an empty value (null, "", [], {}) never overwrites;
/// `evidence` lists are joined. Every path where both held a different
/// value is pushed onto `conflicts`.
pub fn merge_json(base: &Value, patch: &Value, path: &str, conflicts: &mut Vec<String>) -> Value {
    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            let mut out = b.clone();
            for (k, pv) in p {
                let sub = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                let merged = match (k.as_str(), b.get(k), pv) {
                    ("evidence", Some(Value::Array(be)), Value::Array(pe)) => {
                        let mut all = be.clone();
                        for e in pe {
                            if !all.contains(e) {
                                all.push(e.clone());
                            }
                        }
                        Value::Array(all)
                    }
                    (_, Some(bv), _) => merge_json(bv, pv, &sub, conflicts),
                    (_, None, _) => pv.clone(),
                };
                out.insert(k.clone(), merged);
            }
            Value::Object(out)
        }
        _ if is_empty(patch) => base.clone(),
        _ if is_empty(base) => patch.clone(),
        _ => {
            if !same(path, base, patch) {
                conflicts.push(format!("{path}: {patch} kept, {base} dropped"));
            }
            patch.clone()
        }
    }
}

/// `patch`'s facets merged over `base`'s (see [`merge_json`]); returns the
/// conflicts too.
pub(crate) fn merge_facets(base: &Facets, patch: &Facets) -> ifas_entity::AssetResult<(Facets, Vec<String>)> {
    let b = serde_json::to_value(base).map_err(backend)?;
    let p = serde_json::to_value(patch).map_err(backend)?;
    let mut conflicts = Vec::new();
    let m = merge_json(&b, &p, "", &mut conflicts);
    Ok((serde_json::from_value(m).map_err(backend)?, conflicts))
}

/// The serial key a physical facet stands for, if it names a serial. An
/// empty manufacturer reads as `unknown`.
pub fn serial_key(f: &Facets) -> Option<IdentityKey> {
    let p = f.physical.as_ref()?;
    let key = IdentityKey::Serial {
        manufacturer: if p.manufacturer.trim().is_empty() { "unknown".into() } else { p.manufacturer.clone() },
        serial: p.serial.clone(),
    };
    key.validate().ok().map(|_| key)
}

/// The facets whose VALUES differ between `before` and `after`, by name.
/// The evidence is provenance: a further sighting that only adds evidence
/// changes no value.
pub(crate) fn changed_facets(before: &Facets, after: &Facets) -> Vec<String> {
    let (b, a) = (values_only(before), values_only(after));
    FacetKind::ALL
        .iter()
        .filter(|k| b.get(k.as_str()) != a.get(k.as_str()))
        .map(|k| k.as_str().to_string())
        .collect()
}

/// The facets as JSON without their evidence lists.
pub(crate) fn values_only(f: &Facets) -> Value {
    let mut v = serde_json::to_value(f).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        for (_, facet) in o.iter_mut() {
            if let Some(m) = facet.as_object_mut() {
                m.remove("evidence");
            }
        }
    }
    v
}

/// The class `code` in the built-in catalogue.
pub fn class_of(code: &str) -> Option<AssetClass> {
    builtin_classes().into_iter().find(|c| c.code == code)
}

/// The facets `asset`'s class expects and it lacks; `None` when the
/// class is not in the catalogue.
pub fn gaps_of(asset: &Asset) -> Option<Vec<FacetKind>> {
    let class = class_of(&asset.class_code())?;
    Some(class.expects.iter().copied().filter(|f| !asset.has_facet(*f)).collect())
}

impl AsumStore {
    fn need(&self, id: &AssetId) -> AsumResult<Asset> {
        self.read_asset(id)?.ok_or_else(|| AsumError::NotFound(id.to_hex()))
    }

    /// Merge `values` (a JSON object in the facet's own shape) into facet
    /// `kind` of asset `id`, adding the facet when it is absent, with
    /// `evidence` recorded on it. A physical facet that names a serial
    /// gives the asset the serial as an identity. Appends a `facet-set`
    /// event in the evidence's family. All or nothing.
    pub fn set_facet(&self, id: &AssetId, kind: FacetKind, values: Value, evidence: FacetEvidence) -> AsumResult<Asset> {
        self.staged(true, |v| v.set_facet_in(id, kind, values, evidence))
    }

    pub(crate) fn set_facet_in(&self, id: &AssetId, kind: FacetKind, values: Value, evidence: FacetEvidence) -> AsumResult<Asset> {
        let bad = |reason: String| AsumError::BadFacet { facet: kind.as_str().into(), reason };
        if !values.is_object() {
            return Err(bad("the values are not a JSON object".into()));
        }
        let mut asset = self.need(id)?;
        let mut all = serde_json::to_value(&asset.facets).map_err(backend)?;
        let current = all.get(kind.as_str()).cloned().unwrap_or_else(|| serde_json::json!({}));
        let mut merged = merge_json(&current, &values, kind.as_str(), &mut Vec::new());
        let ev = serde_json::to_value(&evidence).map_err(backend)?;
        match merged.get_mut("evidence") {
            Some(Value::Array(a)) => a.push(ev),
            _ => {
                merged["evidence"] = Value::Array(vec![ev]);
            }
        }
        all[kind.as_str()] = merged;
        asset.facets = serde_json::from_value(all).map_err(|e| bad(e.to_string()))?;
        if let Some(key) = serial_key(&asset.facets) {
            asset.add_alias(key);
        }
        self.write_asset(&asset)?;
        // a value given here is said by the evidence's family: the guard's
        // writer records (a person's or a feeder's own write is never held)
        self.note_writers(id, kind.as_str(), &values, std::slice::from_ref(&evidence.family), &evidence.source, &[])?;
        self.append_event_as(
            id,
            &evidence.family,
            "facet-set",
            evidence.at,
            serde_json::json!({ "facet": kind.as_str(), "set": values }),
        )?;
        Ok(asset)
    }

    /// Give asset `id` the class `class`; appends a `class-set` event.
    pub fn set_class(&self, id: &AssetId, class: &str) -> AsumResult<Asset> {
        self.staged(true, |v| v.set_class_in(id, class))
    }

    pub(crate) fn set_class_in(&self, id: &AssetId, class: &str) -> AsumResult<Asset> {
        let mut asset = self.need(id)?;
        let from = asset.class_code();
        asset.class = class.trim().to_string();
        self.write_asset(&asset)?;
        self.note_by_hand(id, false, true)?;
        self.append_event(id, "class-set", serde_json::json!({ "from": from, "to": asset.class }))?;
        Ok(asset)
    }

    /// Every asset whose class (built in, or the estate's own) expects
    /// facets or required attributes the asset lacks — the register's
    /// completeness (ISO 55000). An asset of a class nobody defined has no
    /// expectations.
    pub fn gaps(&self) -> AsumResult<Vec<AssetGap>> {
        use ifas_entity::store::AssetStore;
        let mut out = Vec::new();
        for a in self.all_assets()? {
            if let Some(l) = self.lacks(&a)? {
                if !l.is_empty() {
                    out.push(AssetGap { id: a.id.to_hex(), name: a.name.clone(), class: a.class_code(), missing: l.facets, missing_attributes: l.attributes, unknown_model: l.unknown_model });
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use serde_json::json;

    #[test]
    fn a_facet_is_added_then_merged_with_its_evidence() {
        let s = store();
        let a = host("pump.example.com", "pump");
        let id = a.id;
        s.put_asset(a).unwrap();
        let a = s
            .set_facet(&id, FacetKind::Physical, json!({ "manufacturer": "KSB", "place": "hall 1" }), FacetEvidence::new("aspm", 1.0))
            .unwrap();
        assert_eq!(a.facets.physical.as_ref().unwrap().place, "hall 1");
        let a = s
            .set_facet(&id, FacetKind::Physical, json!({ "place": "hall 2", "meters": { "hours": 120.0 } }), FacetEvidence::new("plnt", 0.8))
            .unwrap();
        let p = a.facets.physical.as_ref().unwrap();
        assert_eq!((p.manufacturer.as_str(), p.place.as_str()), ("KSB", "hall 2"), "untouched fields stay, given ones change");
        assert_eq!(p.meters.get("hours"), Some(&120.0));
        assert_eq!(p.evidence.iter().map(|e| e.family.as_str()).collect::<Vec<_>>(), ["aspm", "plnt"]);
        let ev = s.events(&id).unwrap();
        assert_eq!(ev.iter().map(|e| (e.what.as_str(), e.family.as_str())).collect::<Vec<_>>(),
            [("created", "asum"), ("facet-set", "aspm"), ("facet-set", "plnt")]);
        assert_eq!(ev[2].data["set"]["place"], "hall 2");
        // stored, not just returned
        assert_eq!(s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().place, "hall 2");
    }

    #[test]
    fn a_bad_value_is_refused_and_changes_nothing() {
        let s = store();
        let a = host("b.example.com", "b");
        let id = a.id;
        s.put_asset(a).unwrap();
        let err = s.set_facet(&id, FacetKind::Physical, json!({ "mass_kg": "heavy" }), FacetEvidence::new("asum", 1.0));
        assert!(matches!(err, Err(AsumError::BadFacet { .. })), "{err:?}");
        assert!(s.get_asset(&id).unwrap().unwrap().facets.physical.is_none());
        assert_eq!(s.events(&id).unwrap().len(), 1, "no event for a refused write");
        let ghost = host("ghost.example.com", "g").id;
        assert!(matches!(s.set_facet(&ghost, FacetKind::Data, json!({}), FacetEvidence::new("asum", 1.0)), Err(AsumError::NotFound(_))));
    }

    #[test]
    fn a_serial_on_the_physical_facet_becomes_an_identity() {
        let s = store();
        let a = host("ct.example.com", "ct");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.set_facet(&id, FacetKind::Physical, json!({ "serial": "SN-1" }), FacetEvidence::new("disc", 0.9)).unwrap();
        assert_eq!(s.by_serial("unknown", "sn1").unwrap().unwrap().id, id, "no manufacturer reads as unknown");
    }

    #[test]
    fn gaps_name_the_facets_a_class_expects() {
        let s = store();
        let car = host("car.example.com", "car").with_class("vehicle");
        let cid = car.id;
        s.put_asset(car).unwrap();
        s.set_facet(&cid, FacetKind::Physical, json!({ "serial": "VIN1" }), FacetEvidence::new("aspm", 1.0)).unwrap();
        // the old kind (a physical host) implies nothing once facets exist
        let gaps = s.gaps().unwrap();
        let g = gaps.iter().find(|g| g.id == cid.to_hex()).unwrap();
        assert_eq!(g.class, "vehicle");
        assert_eq!(g.missing, [FacetKind::Compute, FacetKind::Software, FacetKind::Connectivity, FacetKind::Data, FacetKind::Autonomy]);
        // a class outside the catalogue expects nothing
        let odd = thing("odd-1").with_class("our-own-thing");
        let oid = odd.id;
        s.put_asset(odd).unwrap();
        assert!(s.gaps().unwrap().iter().all(|g| g.id != oid.to_hex()));
        // set_class is an event
        s.set_class(&oid, "pump").unwrap();
        assert_eq!(s.events(&oid).unwrap().last().unwrap().what, "class-set");
        assert!(s.gaps().unwrap().iter().any(|g| g.id == oid.to_hex() && g.missing == [FacetKind::Physical]),
            "a pump without its physical facet is a gap");
    }

    #[test]
    fn merge_json_keeps_the_patch_and_names_conflicts() {
        let mut c = Vec::new();
        let m = merge_json(
            &json!({ "a": "x", "b": "", "serial": "ab-1", "evidence": [1] }),
            &json!({ "a": "y", "b": "z", "serial": "AB1", "evidence": [1, 2], "c": null }),
            "physical",
            &mut c,
        );
        assert_eq!(m, json!({ "a": "y", "b": "z", "serial": "AB1", "evidence": [1, 2], "c": null }));
        assert_eq!(c.len(), 1, "only a differs — a serial compares without case and dashes: {c:?}");
        assert!(c[0].starts_with("physical.a"));
    }
}
