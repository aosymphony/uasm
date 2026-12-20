//! Migration of the two registers that came before: pasm's register file
//! and icam's store.
//!
//! Every migration:
//!
//! - is a dry run unless asked for real (`real = false` computes exactly
//!   what a real run would write, merge and report, and writes nothing);
//! - is idempotent: an asset already in the store is counted as
//!   `already_present` and not written again, so a second real run writes
//!   nothing;
//! - never touches its source: the pasm register is only read, and the
//!   icam store is copied to a temporary file and the copy is opened;
//! - is one write transaction: all of it lands, or none of it does;
//! - writes pasm's property record (`pasm`/code: the asset without its
//!   events) beside each pasm asset, and each pasm event with its `code`
//!   and its place `n`, so pasm reads its register back from the store;
//! - merges an asset that arrives with the serial (or another identity)
//!   of an asset already in the store with that asset; the one the
//!   register has known longest keeps its id, as in `merge_by_serial`.
//!
//! The pasm register is read with this module's own serde structs, which
//! mirror pasm's `Asset`, `Event` and `State` (ao-pasm `lib/core`).
//! uasm does not depend on pasm. What the mirror does not name is carried
//! as it is, so a register of a newer pasm is taken in whole.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use ifas_entity::store::AssetStore;
use ifas_entity::{
    class_for_kind, Asset, AssetId, AssetKind, AssetMeta, DiscoverySource, Fabric, FacetEvidence, Facets,
    IdentityKey, Physical, ProvenanceRecord,
};
use serde::{Deserialize, Serialize};

use crate::{backend, UasmError, UasmResult, UasmStore};

/// What a migration read, would write or wrote, found already there,
/// merged, and could not reconcile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MigrationReport {
    /// `pasm` or `icam`.
    pub from: String,
    pub source: String,
    /// `false` = a dry run: nothing was written.
    pub real: bool,
    /// Assets read from the source.
    pub read: usize,
    /// Assets the run writes (a dry run: would write).
    pub would_write: usize,
    /// Assets written (0 on a dry run).
    pub written: usize,
    /// Assets the store already holds (not written again).
    pub already_present: usize,
    /// Relationships read, written (or to be written) and already there.
    pub relationships_read: usize,
    pub relationships_would_write: usize,
    pub relationships_already_present: usize,
    /// Assets united with one already in the store.
    pub merged: Vec<MergeNote>,
    /// What the run could not reconcile (the store's value is kept).
    pub conflicts: Vec<String>,
}

/// One asset of the source united with one already in the store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeNote {
    /// The source asset (`pasm:PMP-01`, or an icam identity label).
    pub asset: String,
    /// The asset it is now part of.
    pub into: String,
    /// The identity that joined them (`serial:KSB/S-1`).
    pub by: String,
}

// ── the pasm register, mirrored ─────────────────────────────────────────

/// pasm's register file: `{ "assets": { "<code>": Asset } }`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PasmRegister {
    #[serde(default)]
    pub assets: BTreeMap<String, PasmAsset>,
}

/// pasm's `Asset`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasmAsset {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub serial: String,
    /// who made it; an older register kept it as the attribute `manufacturer`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manufacturer: String,
    /// the maker's model; an older register kept it as the attribute `model`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub criticality: String,
    pub state: PasmState,
    #[serde(default)]
    pub events: Vec<PasmEvent>,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    /// the account behind each event, in the events' order
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<String>,
    /// every other field pasm keeps (cost centre, parent, position, …),
    /// carried as it is into pasm's record
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

impl PasmAsset {
    /// The asset's own field, else the attribute of that name.
    fn own_or_attr<'a>(&'a self, own: &'a str, attr: &str) -> &'a str {
        if own.trim().is_empty() { self.attrs.get(attr).map_or("", |v| v.trim()) } else { own.trim() }
    }

    fn maker(&self) -> &str {
        self.own_or_attr(&self.manufacturer, "manufacturer")
    }

    fn maker_model(&self) -> &str {
        self.own_or_attr(&self.model, "model")
    }
}

/// pasm's `State`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasmState {
    Acquired,
    InService,
    Idle,
    Retired,
    Disposed,
}

/// pasm's `Event`: what happened and on which day; everything else it says
/// is carried as it is, so an event pasm adds later is taken in too. Money
/// is minor units (cents), as pasm keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasmEvent {
    pub what: String,
    pub on: String,
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

impl PasmEvent {
    fn is_acquired(&self) -> bool {
        self.what == "acquired"
    }
}

/// A pasm date (`YYYY-MM-DD`) as midnight UTC; anything else is now.
fn day(on: &str) -> DateTime<Utc> {
    NaiveDate::parse_from_str(on.trim(), "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc())
        .unwrap_or_else(Utc::now)
}

/// The serial key of a pasm asset: its manufacturer (the field, else the
/// attribute of an older register), else the namespace `unknown`, so two
/// `unknown` serials join only each other.
pub fn pasm_serial_key(a: &PasmAsset) -> Option<IdentityKey> {
    if a.serial.trim().is_empty() {
        return None;
    }
    let mfr = Some(a.maker()).filter(|m| !m.is_empty()).unwrap_or("unknown");
    let key = IdentityKey::Serial { manufacturer: mfr.into(), serial: a.serial.clone() };
    key.validate().ok().map(|_| key)
}

/// The uasm asset a pasm asset becomes: key `Code{pasm, code}`, the
/// serial as an alias, pasm's class, and the physical facet. The register
/// has known it since it was acquired: that date is its first sighting.
pub fn asset_from_pasm(a: &PasmAsset) -> Asset {
    let mut seen = ProvenanceRecord::new(DiscoverySource::Manual, Fabric::Unknown, 1.0, "pasm");
    if let Some(on) = a.events.iter().find(|e| e.is_acquired()).map(|e| &e.on) {
        if NaiveDate::parse_from_str(on.trim(), "%Y-%m-%d").is_ok() {
            seen.observed_at = day(on);
        }
    }
    let class = a.class.trim().to_string();
    let meta: std::collections::HashMap<String, String> =
        a.attrs.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut asset = Asset::new(
        IdentityKey::Code { namespace: "pasm".into(), code: a.code.clone() },
        AssetKind::Other { category: "asset".into(), kind: if class.is_empty() { "asset".into() } else { class.clone() } },
        a.name.clone(),
        AssetMeta::Other(meta),
        seen,
    )
    .with_class(class);
    if let Some(k) = pasm_serial_key(a) {
        asset.add_alias(k);
    }
    asset.facets.physical = Some(Physical {
        manufacturer: a.maker().into(),
        model: a.maker_model().into(),
        serial: a.serial.clone(),
        place: a.place.clone(),
        evidence: vec![FacetEvidence::new("pasm", 1.0)],
        ..Physical::default()
    });
    asset
}

/// pasm's property record of an asset: the asset without its events and
/// the accounts behind them (each event carries its own).
pub fn pasm_record(a: &PasmAsset) -> UasmResult<serde_json::Value> {
    let mut v = serde_json::to_value(a).map_err(backend)?;
    if let Some(o) = v.as_object_mut() {
        o.remove("events");
        o.remove("by");
    }
    Ok(v)
}

/// A pasm event as uasm event data: pasm's own fields (`what`, `on`, …),
/// the asset's pasm `code`, and `n`, its place in the asset's history.
pub fn pasm_event_data(code: &str, n: usize, e: &PasmEvent) -> UasmResult<serde_json::Value> {
    let mut v = serde_json::to_value(e).map_err(backend)?;
    if let Some(o) = v.as_object_mut() {
        o.insert("code".into(), code.into());
        o.insert("n".into(), n.into());
    }
    Ok(v)
}

fn identities(a: &Asset) -> Vec<IdentityKey> {
    std::iter::once(a.primary_identity.clone()).chain(a.aliases.iter().cloned()).collect()
}

impl UasmStore {
    /// An asset already in the store that one of `a`'s identities names,
    /// other than `a` itself, with the key that names it.
    fn holder_of(&self, a: &Asset) -> UasmResult<Option<(Asset, IdentityKey)>> {
        for k in identities(a) {
            if let Some(h) = self.asset_by_identity(&k)? {
                if h.id != a.id {
                    return Ok(Some((h, k)));
                }
            }
        }
        Ok(None)
    }

    /// Read pasm's register file at `path` into the store (see the module
    /// doc). Each asset becomes `Code{pasm, code}` with its serial as an
    /// alias, its class, its physical facet (serial, place; meters empty),
    /// its events in order (family `pasm`, at the event's date), and a
    /// `migrated` event that keeps the stewardship fields (owner, cost,
    /// life, supplier, state, criticality, attributes).
    pub fn migrate_from_pasm(&self, path: &Path, real: bool) -> UasmResult<MigrationReport> {
        let src = |reason: String| UasmError::Source { path: path.display().to_string(), reason };
        let text = std::fs::read_to_string(path).map_err(|e| src(e.to_string()))?;
        let reg: PasmRegister = if text.trim().is_empty() {
            PasmRegister::default()
        } else {
            serde_json::from_str(&text).map_err(|e| src(format!("not a pasm register: {e}")))?
        };
        let mut report = self.staged(real, |v| v.pasm_in(&reg, &path.display().to_string()))?;
        report.real = real;
        report.written = if real { report.would_write } else { 0 };
        Ok(report)
    }

    fn pasm_in(&self, reg: &PasmRegister, source: &str) -> UasmResult<MigrationReport> {
        let mut r = MigrationReport { from: "pasm".into(), source: source.into(), ..Default::default() };
        for a in reg.assets.values() {
            r.read += 1;
            let asset = asset_from_pasm(a);
            if self.asset_by_identity(&asset.primary_identity)?.is_some() || self.read_asset(&asset.id)?.is_some() {
                r.already_present += 1;
                continue;
            }
            let holder = self.holder_of(&asset)?;
            let id = asset.id;
            self.write_asset(&asset)?;
            for (n, e) in a.events.iter().enumerate() {
                let mut data = pasm_event_data(&a.code, n, e)?;
                if let Some(by) = a.by.get(n).filter(|b| !b.is_empty()) {
                    data["by"] = by.as_str().into();
                }
                self.append_event_as(&id, "pasm", &e.what, day(&e.on), data)?;
            }
            self.put_record(&id, "pasm", &a.code, &pasm_record(a)?)?;
            let bought = a.events.iter().find(|e| e.is_acquired());
            let said = |field: &str| bought.and_then(|e| e.rest.get(field));
            let cost = said("cost").and_then(|v| v.as_i64());
            let life_years = said("life_years").and_then(|v| v.as_u64()).unwrap_or(0);
            let supplier = said("supplier").and_then(|v| v.as_str()).unwrap_or_default();
            self.append_event_as(
                &id,
                "uasm",
                "migrated",
                Utc::now(),
                serde_json::json!({
                    "from": "pasm",
                    "source": source,
                    "code": a.code,
                    "owner": a.owner,
                    "cost_minor": cost,
                    "life_years": life_years,
                    "supplier": supplier,
                    "state": a.state,
                    "criticality": a.criticality,
                    "manufacturer": a.maker(),
                    "model": a.maker_model(),
                    "attrs": a.attrs,
                }),
            )?;
            r.would_write += 1;
            if let Some((h, key)) = holder {
                let (keep, gone) = crate::merge::elder(&h, &asset);
                let (_, cs) = self.merge_into(&keep.id, &gone.id)?;
                r.conflicts.extend(cs.into_iter().map(|c| format!("pasm:{}: {c}", a.code)));
                r.merged.push(MergeNote { asset: format!("pasm:{}", a.code), into: keep.id.to_hex(), by: key.label() });
            }
        }
        Ok(r)
    }

    /// Copy the assets and relationships of the old icam store at `path`
    /// into this store (see the module doc). Assets keep their `AssetId`;
    /// the class and the facets their old kind implies are set only where
    /// the asset has none. The CI record (with its status) and the
    /// register record (with its lifecycle and its trail) come along.
    pub fn migrate_from_icam(&self, path: &Path, real: bool) -> UasmResult<MigrationReport> {
        let src = |reason: String| UasmError::Source { path: path.display().to_string(), reason };
        if !path.is_file() {
            return Err(src("no such store file".into()));
        }
        // never the source itself: redb may write on open
        let tmp = tempfile::tempdir().map_err(|e| src(e.to_string()))?;
        let copy = tmp.path().join("icam.redb");
        std::fs::copy(path, &copy).map_err(|e| src(e.to_string()))?;
        let old = UasmStore::open(&copy).map_err(|e| src(format!("not an icam store: {e}")))?;
        let mut report = self.staged(real, |v| v.icam_in(&old, &path.display().to_string()))?;
        report.real = real;
        report.written = if real { report.would_write } else { 0 };
        Ok(report)
    }

    fn icam_in(&self, old: &UasmStore, source: &str) -> UasmResult<MigrationReport> {
        let mut r = MigrationReport { from: "icam".into(), source: source.into(), ..Default::default() };
        // where each old id lives now (itself, or the asset it merged into)
        let mut now_at: BTreeMap<AssetId, AssetId> = BTreeMap::new();
        for mut a in old.all_assets()? {
            r.read += 1;
            if self.read_asset(&a.id)?.is_some() {
                r.already_present += 1;
                now_at.insert(a.id, a.id);
                continue;
            }
            if let Some(h) = self.asset_by_identity(&a.primary_identity)? {
                r.already_present += 1;
                now_at.insert(a.id, h.id);
                continue;
            }
            let id = a.id;
            if a.class.is_empty() {
                a.class = class_for_kind(&a.kind);
            }
            let mut implied = Vec::new();
            if a.facets.is_empty() {
                implied = Facets::implied_by_kind(&a.kind);
                let ev = serde_json::to_value(FacetEvidence::new("icam", 0.5)).map_err(backend)?;
                let mut fj = serde_json::Map::new();
                for f in &implied {
                    fj.insert(f.as_str().into(), serde_json::json!({ "evidence": [ev.clone()] }));
                }
                a.facets = serde_json::from_value(serde_json::Value::Object(fj)).map_err(backend)?;
            }
            let holder = self.holder_of(&a)?;
            self.write_asset(&a)?;
            // the records, as the old store kept them
            if let Some(ci) = old.wait(old.cmdb.get_ci(&id)).map_err(backend)? {
                self.wait(self.cmdb.upsert_ci(&ci)).map_err(backend)?;
            }
            if let Some(m) = old.wait(old.register.get(&id)).map_err(backend)? {
                self.wait(self.register.put(&m)).map_err(backend)?;
            }
            for c in old.wait(old.register.history(&id)).map_err(backend)? {
                self.wait(self.register.record(&id, &c)).map_err(backend)?;
            }
            self.append_event_as(
                &id,
                "uasm",
                "migrated",
                Utc::now(),
                serde_json::json!({
                    "from": "icam",
                    "source": source,
                    "class": a.class,
                    "implied_facets": implied,
                }),
            )?;
            r.would_write += 1;
            now_at.insert(id, id);
            if let Some((h, key)) = holder {
                let (keep, gone) = crate::merge::elder(&h, &a);
                let (keep, gone) = (keep.id, gone.id);
                let (_, cs) = self.merge_into(&keep, &gone)?;
                let label = a.primary_identity.label();
                r.conflicts.extend(cs.into_iter().map(|c| format!("{label}: {c}")));
                r.merged.push(MergeNote { asset: label, into: keep.to_hex(), by: key.label() });
                for v in now_at.values_mut() {
                    if *v == gone {
                        *v = keep;
                    }
                }
                now_at.insert(gone, keep);
                now_at.insert(id, keep);
            }
        }
        // relationships, re-pointed to where their endpoints live now
        for from in old.all_assets()? {
            for rel in old.relationships_from(&from.id)? {
                r.relationships_read += 1;
                let (Some(f), Some(t)) = (now_at.get(&rel.from), now_at.get(&rel.to)) else {
                    r.conflicts.push(format!("relationship {} → {}: an endpoint is not in the store", rel.from.to_hex(), rel.to.to_hex()));
                    continue;
                };
                if f == t {
                    continue;
                }
                if self.get_relationship(f, t, rel.kind)?.is_some() {
                    r.relationships_already_present += 1;
                    continue;
                }
                let mut moved = rel.clone();
                moved.from = *f;
                moved.to = *t;
                self.put_relationship(moved)?;
                r.relationships_would_write += 1;
            }
        }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::{FacetKind, Relationship, RelationshipKind};

    const PASM: &str = r#"{
      "assets": {
        "PMP-01": {
          "code": "PMP-01", "name": "feed pump", "class": "pump", "serial": "S-1",
          "owner": "CC-42", "place": "hall 1", "criticality": "A", "state": "in-service",
          "events": [
            { "what": "acquired", "on": "2019-03-01", "cost": 1400000, "life_years": 10, "supplier": "KSB" },
            { "what": "state-changed", "on": "2019-04-01", "from": "acquired", "to": "in-service", "why": "commissioned" },
            { "what": "moved", "on": "2020-01-01", "from": "store", "to": "hall 1" }
          ],
          "attrs": { "manufacturer": "KSB", "rating": "15kW" }
        },
        "VAN-01": {
          "code": "VAN-01", "name": "service van", "class": "vehicle", "serial": "",
          "owner": "CC-77", "place": "", "criticality": "", "state": "acquired",
          "events": [ { "what": "acquired", "on": "2020-01-01", "cost": 3000000, "life_years": 6, "supplier": "" } ],
          "attrs": {}
        }
      }
    }"#;

    fn pasm_file(dir: &Path) -> std::path::PathBuf {
        let p = dir.join("assets.json");
        std::fs::write(&p, PASM).unwrap();
        p
    }

    #[test]
    fn the_pasm_register_migrates_once_and_its_source_stays() {
        let dir = tempfile::tempdir().unwrap();
        let src = pasm_file(dir.path());
        let s = UasmStore::open(dir.path().join("u.redb")).unwrap();

        let dry = s.migrate_from_pasm(&src, false).unwrap();
        assert_eq!((dry.read, dry.would_write, dry.written, dry.already_present), (2, 2, 0, 0));
        assert_eq!(s.stats().unwrap().asset_count, 0, "a dry run writes nothing");

        let real = s.migrate_from_pasm(&src, true).unwrap();
        assert_eq!((real.read, real.would_write, real.written), (2, 2, 2));
        let pump = s.by_code("pasm", "PMP-01").unwrap().unwrap();
        assert_eq!(pump.class, "pump");
        let p = pump.facets.physical.as_ref().unwrap();
        assert_eq!((p.serial.as_str(), p.place.as_str(), p.manufacturer.as_str()), ("S-1", "hall 1", "KSB"));
        assert!(p.meters.is_empty());
        assert_eq!(s.by_serial("KSB", "S1").unwrap().unwrap().id, pump.id, "the serial is an alias");
        let ev = s.events(&pump.id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["acquired", "state-changed", "moved", "migrated"]);
        assert!(ev[..3].iter().all(|e| e.family == "pasm"));
        assert_eq!(ev[0].at.format("%Y-%m-%d").to_string(), "2019-03-01");
        assert_eq!(ev[0].data["cost"], 1400000);
        assert_eq!(ev[3].data["owner"], "CC-42");
        assert_eq!(ev[3].data["cost_minor"], 1400000);
        assert_eq!((ev[2].data["code"].as_str(), ev[2].data["n"].as_u64()), (Some("PMP-01"), Some(2)));
        let rec = s.record(&pump.id, "pasm", "PMP-01").unwrap().unwrap();
        assert_eq!((rec["owner"].as_str(), rec["state"].as_str()), (Some("CC-42"), Some("in-service")));
        assert!(rec.get("events").is_none());
        // the van has no serial and no physical serial key
        let van = s.by_code("pasm", "VAN-01").unwrap().unwrap();
        assert!(van.aliases.is_empty());

        let again = s.migrate_from_pasm(&src, true).unwrap();
        assert_eq!((again.read, again.would_write, again.written, again.already_present), (2, 0, 0, 2), "a second run writes nothing");
        assert_eq!(s.events(&pump.id).unwrap().len(), 4, "no event twice");
        assert_eq!(std::fs::read_to_string(&src).unwrap(), PASM, "the source is unchanged");
    }

    #[test]
    fn a_pasm_asset_with_a_known_serial_merges_into_the_stored_one() {
        let dir = tempfile::tempdir().unwrap();
        let src = pasm_file(dir.path());
        let s = store();
        let mut seen = host("pump-ctl.example.com", "pump controller");
        seen.add_alias(IdentityKey::Serial { manufacturer: "ksb".into(), serial: "s1".into() });
        let sid = seen.id;
        s.put_asset(seen).unwrap();
        let r = s.migrate_from_pasm(&src, true).unwrap();
        assert_eq!(r.merged.len(), 1);
        let pump = s.by_code("pasm", "PMP-01").unwrap().unwrap();
        assert_eq!(r.merged[0].into, pump.id.to_hex());
        assert_ne!(pump.id, sid, "the register has known the pump since 2019: its id is kept");
        assert_eq!(pump.first_seen.format("%Y-%m-%d").to_string(), "2019-03-01");
        assert!(s.get_asset(&sid).unwrap().is_none(), "the controller is part of the pump now");
        assert_eq!(s.asset_by_identity(&IdentityKey::Fqdn { name: "pump-ctl.example.com".into() }).unwrap().unwrap().id, pump.id);
        assert!(pump.has_facet(FacetKind::Physical));
        let again = s.migrate_from_pasm(&src, true).unwrap();
        assert_eq!((again.would_write, again.already_present, again.merged.len()), (0, 2, 0));
    }

    #[test]
    fn the_maker_every_event_and_every_field_of_pasms_own_register_come_along() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("register.json");
        std::fs::write(
            &src,
            r#"{ "assets": { "P-1": {
              "code": "P-1", "name": "pump", "class": "pump", "serial": "K-1", "manufacturer": "KSB", "model": "CP 80",
              "owner": "CC-1", "criticality": "A", "cost_centre": "CC-9", "parent": "LINE", "state": "in-service",
              "events": [
                { "what": "acquired", "on": "2021-03-01", "cost": 1400000, "life_years": 15, "supplier": "KSB",
                  "foreign": { "currency": "USD", "amount": 1500000 } },
                { "what": "criticality-set", "on": "2022-01-01", "from": "", "to": "A", "why": "single line" },
                { "what": "not-yet-known", "on": "2023-01-01", "detail": 7 }
              ],
              "by": ["ann", "", "bob"]
            } } }"#,
        )
        .unwrap();
        let s = store();
        assert_eq!(s.migrate_from_pasm(&src, true).unwrap().written, 1);
        let a = s.by_serial("KSB", "K-1").unwrap().unwrap();
        let p = a.facets.physical.as_ref().unwrap();
        assert_eq!((p.manufacturer.as_str(), p.model.as_str()), ("KSB", "CP 80"));
        let ev = s.events(&a.id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["acquired", "criticality-set", "not-yet-known", "migrated"]);
        assert_eq!(ev[0].data["foreign"]["currency"], "USD");
        assert_eq!((ev[0].data["by"].as_str(), ev[1].data.get("by"), ev[2].data["by"].as_str()), (Some("ann"), None, Some("bob")));
        assert_eq!((ev[1].data["why"].as_str(), ev[2].data["detail"].as_i64()), (Some("single line"), Some(7)));
        assert_eq!((ev[3].data["cost_minor"].as_i64(), ev[3].data["model"].as_str()), (Some(1400000), Some("CP 80")));
        let rec = s.record(&a.id, "pasm", "P-1").unwrap().unwrap();
        assert_eq!((rec["cost_centre"].as_str(), rec["parent"].as_str(), rec["model"].as_str()), (Some("CC-9"), Some("LINE"), Some("CP 80")));
        assert!(rec.get("events").is_none() && rec.get("by").is_none());
    }

    #[test]
    fn a_broken_pasm_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.json");
        std::fs::write(&p, "{ not json").unwrap();
        assert!(matches!(store().migrate_from_pasm(&p, false), Err(UasmError::Source { .. })));
        assert!(matches!(store().migrate_from_pasm(&dir.path().join("none.json"), false), Err(UasmError::Source { .. })));
    }

    fn sha(p: &Path) -> Vec<u8> {
        std::fs::read(p).unwrap()
    }

    #[test]
    fn the_icam_store_migrates_with_its_ids_records_and_relationships() {
        let dir = tempfile::tempdir().unwrap();
        let old_path = dir.path().join("icam.redb");
        let (hid, did, nid);
        {
            // an icam store as icam wrote it: no classes, no facets
            let old = UasmStore::open(&old_path).unwrap();
            let h = host("host.example.com", "host");
            let d = host("db.example.com", "db");
            let n = thing("nic-1");
            hid = h.id;
            did = d.id;
            nid = n.id;
            old.ingest(vec![h, d, n], vec![Relationship::new(did, hid, RelationshipKind::HostedOn, sighting())]).unwrap();
            old.wait(old.register.transition(&hid, icaf_asset::Lifecycle::Ordered)).unwrap();
            let mut ci = old.wait(old.cmdb.get_ci(&hid)).unwrap().unwrap();
            ci.status = icsf_configuration::CiStatus::Degraded;
            old.wait(old.cmdb.upsert_ci(&ci)).unwrap();
        }
        let before = sha(&old_path);
        let s = UasmStore::open(dir.path().join("u.redb")).unwrap();

        let dry = s.migrate_from_icam(&old_path, false).unwrap();
        assert_eq!((dry.read, dry.would_write, dry.relationships_would_write), (3, 3, 1));
        assert_eq!(s.stats().unwrap().asset_count, 0);

        let real = s.migrate_from_icam(&old_path, true).unwrap();
        assert_eq!((real.read, real.written, real.relationships_would_write), (3, 3, 1));
        let h = s.get_asset(&hid).unwrap().unwrap();
        assert_eq!(h.class, "server", "the class the old kind stands for");
        assert_eq!(h.facets.present(), [FacetKind::Physical, FacetKind::Compute, FacetKind::Software]);
        assert_eq!(h.facets.physical.as_ref().unwrap().evidence[0].family, "icam");
        assert!(s.get_asset(&nid).unwrap().unwrap().facets.is_empty(), "an Other kind implies no facet");
        assert_eq!(s.relationships_from(&did).unwrap().len(), 1);
        assert_eq!(s.wait(s.register.get(&hid)).unwrap().unwrap().lifecycle, icaf_asset::Lifecycle::Ordered, "the register record comes along");
        assert_eq!(s.wait(s.cmdb.get_ci(&hid)).unwrap().unwrap().status, icsf_configuration::CiStatus::Degraded, "the CI record comes along");
        assert_eq!(s.events(&hid).unwrap().last().unwrap().what, "migrated");

        let again = s.migrate_from_icam(&old_path, true).unwrap();
        assert_eq!((again.would_write, again.already_present, again.relationships_would_write, again.relationships_already_present), (0, 3, 0, 1));
        assert_eq!(sha(&old_path), before, "the source is unchanged");
    }

    #[test]
    fn a_class_and_facets_already_set_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old_path = dir.path().join("icam.redb");
        let vid;
        {
            let old = UasmStore::open(&old_path).unwrap();
            let mut v = host("vm.example.com", "vm").with_class("vm");
            v.facets.ensure(FacetKind::Compute);
            vid = v.id;
            old.ingest(vec![v], vec![]).unwrap();
        }
        let s = store();
        s.migrate_from_icam(&old_path, true).unwrap();
        let v = s.get_asset(&vid).unwrap().unwrap();
        assert_eq!(v.class, "vm");
        assert_eq!(v.facets.present(), [FacetKind::Compute]);
        assert!(matches!(s.migrate_from_icam(&dir.path().join("none.redb"), false), Err(UasmError::Source { .. })));
    }
}
