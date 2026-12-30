//! THE GUARD: a feeder never silently overwrites what another family said
//! an asset IS and WHERE it is.
//!
//! Every write of an asset through [`AsumStore::put_asset`] (ingest, a
//! migration, a feeding family's own write path) passes the guard before
//! the facets are merged. For the body fields of a facet ([`GUARDED`]:
//! manufacturer, model, serial, place, mass) a value that CONTRADICTS the
//! stored one is held back when the stored one is another family's:
//!
//! - the stored value stays; the incoming one is queued as a REVIEW (the
//!   asset's record of the discipline [`REVIEW_DISCIPLINE`], key
//!   `<facet>.<field>`) and a [`CONFLICT_EVENT`] is appended — once per
//!   contradicting value, not again while that review is open;
//! - a value a person decided to keep against exactly this incoming value
//!   (a review `kept`) is held back again without a new review;
//! - a person decides with [`AsumStore::decide_review`]: take the incoming
//!   value (written with the evidence family `review`) or keep the stored
//!   one.
//!
//! The stored value is the FEEDER'S OWN — and a newer value of it simply
//! replaces it (a server moved to another rack is in the other rack now) —
//! when:
//!
//! 1. the feeder says so ([`Feed::own`]: a field it knows it wrote, from
//!    records of its own);
//! 2. else the field's writer record (discipline [`WRITER_DISCIPLINE`],
//!    key `<facet>.<field>`, written by every write that sets the field)
//!    names one of the feeder's families and still holds the stored value;
//! 3. else (no writer record: a record written before writer records
//!    existed) every family the stored facet's evidence names is one of
//!    the feeder's.
//!
//! The estate may say whose word counts ([`crate::rules`], PRECEDENCE):
//! between two families it names, the stronger one's value is kept or
//! written and nobody is asked.
//!
//! The feeder's families are the families of the incoming facet's
//! evidence. Readings (power, meters) and every field outside [`GUARDED`]
//! are not guarded: the newest wins.

use std::collections::{BTreeMap, BTreeSet};

use ifas_entity::{Asset, AssetId, AssetResult, FacetEvidence, FacetKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{backend, AsumError, AsumResult, AsumStore};

/// The register discipline of the review queue.
pub const REVIEW_DISCIPLINE: &str = "review";
/// The review queue's discipline before the guard moved into the register
/// (discovery's own); read beside [`REVIEW_DISCIPLINE`], never written.
pub const LEGACY_REVIEW_DISCIPLINE: &str = "disc-review";
/// The register discipline of the guarded fields' last writers.
pub const WRITER_DISCIPLINE: &str = "facet-writer";
/// The event a held-back value appends.
pub const CONFLICT_EVENT: &str = "facet-conflict";
/// The event a decided review appends.
pub const DECIDED_EVENT: &str = "facet-review-decided";
/// The evidence family a value taken by a person's decision is written as.
pub const REVIEW_FAMILY: &str = "review";

/// The body fields of a facet an incoming value never overwrites when
/// another family wrote them: what the asset IS and WHERE it is.
pub const GUARDED: &[(&str, &str)] = &[
    ("physical", "manufacturer"),
    ("physical", "model"),
    ("physical", "serial"),
    ("physical", "place"),
    ("physical", "mass_kg"),
];

/// What a feeder tells the guard beyond the asset it writes.
#[derive(Debug, Clone, Default)]
pub struct Feed {
    /// The collector or import that brought the asset (`redfish`, `bacnet`
    /// …); shown in a review.
    pub collector: String,
    /// Where each field's value was read (`physical.place` → a URI and the
    /// place in the answer); a review shows it. A field without one shows
    /// the facet evidence's source.
    pub sources: BTreeMap<String, String>,
    /// The fields (`physical.place`) whose stored value the feeder knows it
    /// wrote itself (rule 1 of the module doc).
    pub own: BTreeSet<String>,
}

/// What the guard did to one asset write.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Guarded {
    /// The fields held back (`physical.place`): the stored value stays.
    pub held: Vec<String>,
    /// The reviews queued or still open for them (a value kept before is
    /// held without one).
    pub reviews: Vec<Review>,
}

/// An incoming value held back for a person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    /// The asset (hex id).
    pub asset: String,
    pub name: String,
    pub facet: String,
    pub field: String,
    /// What the register holds (and keeps until a person decides).
    pub stored: Value,
    /// The families whose evidence the stored facet carries.
    pub stored_by: Vec<String>,
    /// The value the feeder brought.
    pub discovered: Value,
    /// The feeder's families (the incoming facet's evidence).
    #[serde(default)]
    pub family: Vec<String>,
    pub source: String,
    pub confidence: f32,
    #[serde(default)]
    pub collector: String,
    pub at: String,
    /// `open` | `taken` (the incoming value was written) | `kept` (the
    /// stored value stays; the same incoming value is not asked again).
    pub state: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub decided_by: String,
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// The same value, as the register compares it: a serial without blanks
/// and dashes, case ignored; numbers by value; text trimmed.
pub fn same_value(field: &str, a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(x), Value::String(y)) if field == "serial" || field.ends_with(".serial") => {
            let n = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_ascii_uppercase();
            n(x) == n(y)
        }
        (Value::String(x), Value::String(y)) => x.trim() == y.trim(),
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

pub(crate) fn facet_json(asset: &Asset, facet: &str) -> AssetResult<Value> {
    Ok(serde_json::to_value(&asset.facets).map_err(backend)?.get(facet).cloned().unwrap_or(Value::Null))
}

/// The families a facet's evidence names, sorted, once each.
pub(crate) fn families(facet: &Value) -> Vec<String> {
    let mut v: Vec<String> = facet
        .get("evidence")
        .and_then(Value::as_array)
        .map(|ev| ev.iter().filter_map(|e| e.get("family").and_then(Value::as_str).map(crate::renamed_families::current_owned)).collect())
        .unwrap_or_default();
    v.sort();
    v.dedup();
    v
}

pub(crate) fn evidence_of(facet: &Value) -> Vec<FacetEvidence> {
    facet
        .get("evidence")
        .and_then(Value::as_array)
        .map(|ev| ev.iter().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect())
        .unwrap_or_default()
}

/// Blank `field` of `facet` (an empty value never overwrites a stored one
/// in the merge, so the stored value stays).
fn blank(asset: &mut Asset, facet: &str, field: &str) -> AssetResult<()> {
    let mut all = serde_json::to_value(&asset.facets).map_err(backend)?;
    if let Some(Value::Object(f)) = all.get_mut(facet) {
        if let Some(v) = f.get_mut(field) {
            *v = match v {
                Value::String(_) => Value::String(String::new()),
                _ => Value::Null,
            };
        }
    }
    asset.facets = serde_json::from_value(all).map_err(backend)?;
    Ok(())
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl AsumStore {
    /// The review of `key` on `id`: the queue's record, else the legacy
    /// discipline's.
    fn review_record(&self, id: &AssetId, key: &str) -> AssetResult<Option<Review>> {
        for d in [REVIEW_DISCIPLINE, LEGACY_REVIEW_DISCIPLINE] {
            if let Some(v) = self.record(id, d, key)? {
                return Ok(serde_json::from_value(v).ok());
            }
        }
        Ok(None)
    }

    /// Is the stored value of `key` the feeder's own (rules 1–3)?
    fn own_value(&self, id: &AssetId, key: &str, old: &Value, stored_by: &[String], feeder: &[String], feed: &Feed) -> AssetResult<bool> {
        let field = key.split_once('.').map_or(key, |(_, f)| f);
        if feed.own.contains(key) {
            return Ok(true);
        }
        if let Some(w) = self.record(id, WRITER_DISCIPLINE, key)? {
            if w.get("value").is_some_and(|v| same_value(field, v, old)) {
                // a writer record names the family as it was called then ([`crate::renamed_families`])
                let by: Vec<&str> = w.get("families").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(crate::renamed_families::current).collect()).unwrap_or_default();
                return Ok(by.iter().any(|f| feeder.iter().any(|g| g == f)));
            }
        }
        Ok(stored_by.iter().all(|f| feeder.contains(f)))
    }

    /// The families that wrote the stored value of `key`: its writer
    /// record's, else those the facet's evidence names.
    pub(crate) fn writers(&self, id: &AssetId, key: &str, old: &Value, stored_by: &[String]) -> AssetResult<Vec<String>> {
        let field = key.split_once('.').map_or(key, |(_, f)| f);
        if let Some(w) = self.record(id, WRITER_DISCIPLINE, key)?.filter(|w| w.get("value").is_some_and(|v| same_value(field, v, old))) {
            if let Some(a) = w.get("families").and_then(Value::as_array) {
                return Ok(a.iter().filter_map(Value::as_str).map(crate::renamed_families::current_owned).collect());
            }
        }
        Ok(stored_by.to_vec())
    }

    /// Run the guard on `incoming` against the stored `existing`: blank
    /// every held field in `incoming` and return what was held, with the
    /// reviews to write.
    pub(crate) fn guard(&self, incoming: &mut Asset, existing: &Asset, feed: &Feed) -> AssetResult<Guarded> {
        let mut out = Guarded::default();
        let at = now();
        let rules = self.rules().map_err(backend)?;
        for (facet, field) in GUARDED {
            let inf = facet_json(incoming, facet)?;
            let new = inf.get(*field).cloned().unwrap_or(Value::Null);
            if is_empty(&new) {
                continue;
            }
            let sf = facet_json(existing, facet)?;
            let old = sf.get(*field).cloned().unwrap_or(Value::Null);
            if is_empty(&old) || same_value(field, &old, &new) {
                continue;
            }
            let key = format!("{facet}.{field}");
            let stored_by = families(&sf);
            let feeder = families(&inf);
            if self.own_value(&existing.id, &key, &old, &stored_by, &feeder, feed)? {
                continue;
            }
            // the estate's precedence, where it names both sides ([`crate::rules`])
            let wins = rules.feeder_wins(&key, &feeder, &self.writers(&existing.id, &key, &old, &stored_by)?);
            if wins == Some(true) {
                continue;
            }
            blank(incoming, facet, field)?;
            out.held.push(key.clone());
            if wins == Some(false) {
                continue;
            }
            if let Some(p) = self.review_record(&existing.id, &key)? {
                if p.state == "kept" && same_value(field, &p.discovered, &new) {
                    continue;
                }
            }
            let ev = evidence_of(&inf);
            let source = feed
                .sources
                .get(&key)
                .cloned()
                .or_else(|| ev.iter().map(|e| e.source.clone()).find(|s| !s.is_empty()))
                .unwrap_or_default();
            let confidence = ev.iter().map(|e| e.confidence).fold(0.0_f32, f32::max);
            out.reviews.push(Review {
                asset: existing.id.to_hex(),
                name: existing.name.clone(),
                facet: facet.to_string(),
                field: field.to_string(),
                stored: old,
                stored_by,
                discovered: new,
                family: feeder,
                source,
                confidence,
                collector: feed.collector.clone(),
                at: at.clone(),
                state: "open".into(),
                decided_by: String::new(),
            });
        }
        Ok(out)
    }

    /// Write the reviews the guard queued: the record, and the conflict
    /// event unless the same value is under review already.
    pub(crate) fn queue_reviews(&self, id: &AssetId, reviews: &[Review]) -> AssetResult<()> {
        for r in reviews {
            let key = format!("{}.{}", r.facet, r.field);
            let open_same = self.review_record(id, &key)?.is_some_and(|p| p.state == "open" && same_value(&r.field, &p.discovered, &r.discovered));
            let v = serde_json::to_value(r).map_err(backend)?;
            self.put_record(id, REVIEW_DISCIPLINE, &key, &v)?;
            if !open_same {
                self.append_event(id, CONFLICT_EVENT, v)?;
            }
        }
        Ok(())
    }

    /// Note who set the guarded fields `facet` of `values` names (the
    /// writer records of rule 2), skipping the `held` ones. A field whose
    /// record says the same already is not rewritten.
    pub(crate) fn note_writers(&self, id: &AssetId, facet: &str, values: &Value, by: &[String], source: &str, held: &[String]) -> AssetResult<()> {
        if by.is_empty() {
            return Ok(());
        }
        for (f, field) in GUARDED.iter().filter(|(f, _)| *f == facet) {
            let key = format!("{f}.{field}");
            let Some(v) = values.get(*field).filter(|v| !is_empty(v)) else { continue };
            if held.contains(&key) {
                continue;
            }
            let rec = serde_json::json!({ "families": by, "value": v, "at": now(), "source": source });
            if let Some(w) = self.record(id, WRITER_DISCIPLINE, &key)? {
                if w.get("families") == rec.get("families") && w.get("value").is_some_and(|x| same_value(field, x, v)) {
                    continue;
                }
            }
            self.put_record(id, WRITER_DISCIPLINE, &key, &rec)?;
        }
        Ok(())
    }

    /// Write one asset as [`AssetStore::put_asset`] does, with what the
    /// feeder says beyond it (its collector, the per-field sources, the
    /// fields it knows are its own). Returns what the guard held back.
    ///
    /// [`AssetStore::put_asset`]: ifas_entity::store::AssetStore::put_asset
    pub fn put_asset_fed(&self, mut asset: Asset, feed: &Feed) -> AssetResult<Guarded> {
        self.redirect(&mut asset)?;
        let guarded = match self.read_asset(&asset.id)? {
            Some(existing) if !asset.facets.is_empty() => self.guard(&mut asset, &existing, feed)?,
            _ => Guarded::default(),
        };
        let id = asset.id;
        let phys = facet_json(&asset, "physical")?;
        self.upsert(asset)?;
        if !phys.is_null() {
            let by = families(&phys);
            let source = evidence_of(&phys).into_iter().map(|e| e.source).find(|s| !s.is_empty()).unwrap_or_default();
            self.note_writers(&id, "physical", &phys, &by, &source, &guarded.held)?;
        }
        self.queue_reviews(&id, &guarded.reviews)?;
        Ok(guarded)
    }

    /// The reviews in the register (`open` only unless `all`), by asset
    /// name, facet and field. A review of the legacy discipline is listed
    /// unless the queue holds one of the same asset and field.
    pub fn reviews(&self, all: bool) -> AssetResult<Vec<Review>> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for d in [REVIEW_DISCIPLINE, LEGACY_REVIEW_DISCIPLINE] {
            for (id, k, v) in self.records_of(d)? {
                if !seen.insert((id, k)) {
                    continue;
                }
                if let Ok(r) = serde_json::from_value::<Review>(v) {
                    if all || r.state == "open" {
                        out.push(r);
                    }
                }
            }
        }
        out.sort_by(|a, b| (&a.name, &a.facet, &a.field).cmp(&(&b.name, &b.facet, &b.field)));
        Ok(out)
    }

    /// A person decides a review: `take` writes the incoming value into the
    /// facet (evidence family [`REVIEW_FAMILY`], the review's confidence and
    /// source), otherwise the stored value stays and the same incoming
    /// value is not asked again. Appends a [`DECIDED_EVENT`] naming `by`.
    /// The asset is named by its hex id or a unique prefix of it; the field
    /// as `<facet>.<field>`. All or nothing.
    pub fn decide_review(&self, asset: &str, field: &str, take: bool, by: &str) -> AsumResult<Review> {
        let refused = |reason: String| AsumError::BadFacet { facet: field.trim().to_string(), reason };
        let key = field.trim().to_string();
        let (facet, fname) = key.split_once('.').ok_or_else(|| refused("name it as <facet>.<field>, e.g. physical.place".to_string()))?;
        let kind = FacetKind::parse(facet).ok_or_else(|| refused(format!("{facet} is no facet")))?;
        let want = asset.trim().to_ascii_lowercase();
        let mut hits: Vec<(AssetId, Review)> = Vec::new();
        for d in [REVIEW_DISCIPLINE, LEGACY_REVIEW_DISCIPLINE] {
            for (id, k, v) in self.records_of(d)? {
                if k == key && id.to_hex().starts_with(&want) && !hits.iter().any(|(h, _)| *h == id) {
                    if let Ok(r) = serde_json::from_value::<Review>(v) {
                        hits.push((id, r));
                    }
                }
            }
        }
        let (id, mut r) = match hits.len() {
            0 => return Err(AsumError::NotFound(format!("review of {key} on an asset {asset}"))),
            1 => hits.into_iter().next().unwrap(),
            n => return Err(refused(format!("{n} assets start with {asset}: give more of the id"))),
        };
        if r.state != "open" {
            return Err(refused(format!("the review on {} is {} already", r.name, r.state)));
        }
        r.state = if take { "taken" } else { "kept" }.into();
        r.decided_by = by.into();
        let v = serde_json::to_value(&r).map_err(backend)?;
        self.atomically(|view| {
            if take {
                // a value a person takes replaces the stored one
                let mut values = serde_json::Map::new();
                values.insert(fname.to_string(), r.discovered.clone());
                view.set_facet(&id, kind, Value::Object(values), FacetEvidence::new(REVIEW_FAMILY, r.confidence).with_source(r.source.clone()))?;
            }
            view.put_record(&id, REVIEW_DISCIPLINE, &key, &v)?;
            view.delete_record(&id, LEGACY_REVIEW_DISCIPLINE, &key)?;
            view.append_event(&id, DECIDED_EVENT, v.clone())?;
            Ok(())
        })?;
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{Facets, Physical};
    use serde_json::json;

    fn body(family: &str, place: &str, serial: &str) -> Facets {
        Facets {
            physical: Some(Physical {
                manufacturer: "KSB".into(),
                serial: serial.into(),
                place: place.into(),
                evidence: vec![FacetEvidence::new(family, 0.8).with_source(format!("{family}://feed"))],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn sighting_of(code: &str, f: Facets) -> Asset {
        let mut a = thing(code);
        a.facets = f;
        a
    }

    fn place_of(s: &AsumStore, id: &AssetId) -> String {
        s.get_asset(id).unwrap().unwrap().facets.physical.unwrap().place
    }

    // tests: ingest, set facet
    #[test]
    fn a_second_feeder_never_overwrites_the_first_ones_place() {
        let s = store();
        // aspm registers the pump in hall 1
        let a = sighting_of("P1", body("aspm", "hall 1", "SN-1"));
        let id = a.id;
        s.put_asset(a).unwrap();
        // plnt, a second feeder, says hall 2: held, queued, an event
        s.put_asset(sighting_of("P1", body("plnt", "hall 2", "SN-1"))).unwrap();
        assert_eq!(place_of(&s, &id), "hall 1", "the stored place stays");
        let r = s.reviews(false).unwrap();
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!((r[0].field.as_str(), r[0].stored.clone(), r[0].discovered.clone()), ("place", json!("hall 1"), json!("hall 2")));
        assert_eq!(r[0].stored_by, vec!["aspm"]);
        assert_eq!(r[0].family, vec!["plnt"]);
        assert_eq!(r[0].source, "plnt://feed", "the facet evidence's source");
        let conflicts = |s: &AsumStore| s.events(&id).unwrap().iter().filter(|e| e.what == CONFLICT_EVENT).count();
        assert_eq!(conflicts(&s), 1);
        // the same value again: still one review, no second event
        s.put_asset(sighting_of("P1", body("plnt", "hall 2", "SN-1"))).unwrap();
        assert_eq!(s.reviews(false).unwrap().len(), 1);
        assert_eq!(conflicts(&s), 1, "an open review is not raised twice");
        // a person keeps the stored place: the same value is not asked again
        let k = s.decide_review(&id.to_hex()[..10], "physical.place", false, "bs29").unwrap();
        assert_eq!(k.state, "kept");
        s.put_asset(sighting_of("P1", body("plnt", "hall 2", "SN-1"))).unwrap();
        assert!(s.reviews(false).unwrap().is_empty(), "kept against exactly this value");
        assert_eq!(place_of(&s, &id), "hall 1");
        // another value is asked again; taken, it is written
        s.put_asset(sighting_of("P1", body("plnt", "hall 3", "SN-1"))).unwrap();
        let t = s.decide_review(&id.to_hex(), "physical.place", true, "bs29").unwrap();
        assert_eq!(t.state, "taken");
        let p = s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap();
        assert_eq!(p.place, "hall 3");
        assert!(p.evidence.iter().any(|e| e.family == REVIEW_FAMILY && e.source == "plnt://feed"), "{:?}", p.evidence);
        assert!(s.events(&id).unwrap().iter().any(|e| e.what == DECIDED_EVENT));
        assert!(s.decide_review(&id.to_hex(), "physical.place", true, "bs29").is_err(), "decided already");
    }

    #[test]
    fn a_feeder_refreshes_its_own_values_and_the_readings() {
        let s = store();
        let a = sighting_of("P2", body("plnt", "hall 1", "SN-2"));
        let id = a.id;
        s.put_asset(a).unwrap();
        // aspm adds the mass: the facet now carries both families
        s.set_facet(&id, FacetKind::Physical, json!({ "mass_kg": 80.0 }), FacetEvidence::new("aspm", 1.0)).unwrap();
        // plnt moves it: its own place (the writer record), no review
        let mut moved = body("plnt", "hall 2", "SN-2");
        moved.physical.as_mut().unwrap().power_w = Some(500.0);
        s.put_asset(sighting_of("P2", moved)).unwrap();
        assert_eq!(place_of(&s, &id), "hall 2");
        assert!(s.reviews(true).unwrap().is_empty());
        // but plnt's other mass is aspm's to say
        let mut heavier = body("plnt", "hall 2", "SN-2");
        heavier.physical.as_mut().unwrap().mass_kg = Some(95.0);
        heavier.physical.as_mut().unwrap().power_w = Some(650.0);
        let g = s.put_asset_fed(sighting_of("P2", heavier), &Feed::default()).unwrap();
        assert_eq!(g.held, vec!["physical.mass_kg"]);
        let p = s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap();
        assert_eq!(p.mass_kg, Some(80.0));
        assert_eq!(p.power_w, Some(650.0), "a reading is never guarded");
    }

    #[test]
    fn a_feeder_may_name_its_own_fields_and_sources() {
        let s = store();
        let a = sighting_of("P3", body("disc", "rack A", "SN-3"));
        let id = a.id;
        s.put_asset(a).unwrap();
        s.set_facet(&id, FacetKind::Physical, json!({ "model": "Etanorm" }), FacetEvidence::new("aspm", 1.0)).unwrap();
        // writer records gone (a register from before them): the evidence
        // rule alone would hold disc's new rack — the feeder says it is its own
        s.delete_record(&id, WRITER_DISCIPLINE, "physical.place").unwrap();
        let feed = Feed { own: ["physical.place".to_string()].into(), ..Default::default() };
        let g = s.put_asset_fed(sighting_of("P3", body("disc", "rack B", "SN-3")), &feed).unwrap();
        assert!(g.held.is_empty(), "{g:?}");
        assert_eq!(place_of(&s, &id), "rack B");
        // the model is aspm's: held, with the per-field source and collector
        let mut other = body("disc", "rack B", "SN-3");
        other.physical.as_mut().unwrap().model = "Etabloc".into();
        let feed = Feed { collector: "redfish".into(), sources: [("physical.model".to_string(), "https://bmc/redfish/v1/Chassis/1#/Model".to_string())].into(), ..Default::default() };
        let g = s.put_asset_fed(sighting_of("P3", other), &feed).unwrap();
        assert_eq!(g.held, vec!["physical.model"]);
        assert_eq!(g.reviews[0].source, "https://bmc/redfish/v1/Chassis/1#/Model");
        assert_eq!(g.reviews[0].collector, "redfish");
        assert_eq!(s.get_asset(&id).unwrap().unwrap().facets.physical.unwrap().model, "Etanorm");
    }

    #[test]
    fn a_legacy_review_is_listed_and_decided() {
        let s = store();
        let a = sighting_of("P4", body("aspm", "hall 1", "SN-4"));
        let id = a.id;
        s.put_asset(a).unwrap();
        let old = json!({ "asset": id.to_hex(), "name": "P4", "facet": "physical", "field": "place", "stored": "hall 1",
            "stored_by": ["aspm"], "discovered": "hall 9", "source": "https://bmc#/Location", "confidence": 0.6,
            "collector": "redfish", "at": "2026-12-06T04:00:00Z", "state": "open" });
        s.put_record(&id, LEGACY_REVIEW_DISCIPLINE, "physical.place", &old).unwrap();
        let r = s.reviews(false).unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].family.is_empty(), "an old review reads without the feeder's families");
        s.decide_review(&id.to_hex(), "physical.place", true, "bs29").unwrap();
        assert_eq!(place_of(&s, &id), "hall 9");
        assert!(s.record(&id, LEGACY_REVIEW_DISCIPLINE, "physical.place").unwrap().is_none(), "moved to the queue");
        assert_eq!(s.reviews(true).unwrap()[0].state, "taken");
    }
}
