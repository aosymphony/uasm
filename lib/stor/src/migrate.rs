//! Migration of the two registers that came before: aspm's register file
//! and asim's store.
//!
//! Every migration:
//!
//! - is a dry run unless asked for real (`real = false` computes exactly
//!   what a real run would write, merge and report, and writes nothing);
//! - is repeatable: an asset already in the store that the source says
//!   nothing new about is counted as `already_present` and not written
//!   again, so a run over an unchanged source writes nothing;
//! - never touches its source: the aspm register is only read, and the
//!   asim store is copied to a temporary file and the copy is opened;
//! - is one write transaction: all of it lands, or none of it does;
//! - writes aspm's property record (`aspm`/code: the asset without its
//!   events) beside each aspm asset, and each aspm event with its `code`
//!   and its place `n`, so aspm reads its register back from the store;
//! - merges an asset that arrives with the serial (or another identity)
//!   of an asset already in the store with that asset; the one the
//!   register has known longest keeps its id, as in `merge_by_serial`.
//!
//! aspm keeps its register and goes on working in it, so a further run
//! from aspm BRINGS A TAKEN-OVER ASSET UP TO DATE (`would_update`,
//! `updated`):
//!
//! - the events the store does not hold yet are appended, each with its
//!   place `n`; an event the store holds is never written again;
//! - aspm's record is replaced by what aspm says now;
//! - the name, the class and the body fields of the physical facet
//!   (manufacturer, model, serial, place) follow where the store still
//!   says what aspm said before, and the serial becomes an alias;
//! - a body field another family wrote passes the guard ([`crate::guard`]):
//!   the stored value stays and aspm's waits as a review; a name or class
//!   another family set stays and is reported as a conflict;
//! - every other facet, key, sighting, tag, record and event of the asset
//!   stays as it is.
//!
//! The aspm register is read with this module's own serde structs, which
//! mirror aspm's `Asset`, `Event` and `State` (ao-aspm `lib/core`).
//! asum does not depend on aspm. What the mirror does not name is carried
//! as it is, so a register of a newer aspm is taken in whole.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use ifas_entity::store::AssetStore;
use ifas_entity::{
    class_for_kind, Asset, AssetId, AssetKind, AssetMeta, DiscoverySource, Fabric, FacetEvidence, Facets,
    IdentityKey, Physical, ProvenanceRecord,
};
use serde::{Deserialize, Serialize};

use crate::guard::{same_value, Feed};
use crate::{backend, AsumError, AsumResult, AsumStore};

/// The last real take-in from one source family: when, from which file,
/// and what it did. Kept as a register document (kind `take-in`, id the
/// family), so `stats` answers how old the register's copy of aspm is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeIn {
    pub from: String,
    pub source: String,
    pub at: DateTime<Utc>,
    pub read: usize,
    pub written: usize,
    pub updated: usize,
    pub already_present: usize,
}

const TAKE_IN: &str = "take-in";

/// What a migration read, would write or wrote, found already there,
/// merged, and could not reconcile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MigrationReport {
    /// `aspm` or `asim`.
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
    /// Assets the store already holds as the source has them (not written
    /// again).
    pub already_present: usize,
    /// Assets the store already holds that the run brings up to date (a
    /// dry run: would bring). `read` = `would_write` + `would_update` +
    /// `already_present`.
    #[serde(default)]
    pub would_update: usize,
    /// Assets brought up to date (0 on a dry run).
    #[serde(default)]
    pub updated: usize,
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
    /// The source asset (`aspm:PMP-01`, or an asim identity label).
    pub asset: String,
    /// The asset it is now part of.
    pub into: String,
    /// The identity that joined them (`serial:KSB/S-1`).
    pub by: String,
}

// ── the aspm register, mirrored ─────────────────────────────────────────

/// aspm's register file: `{ "assets": { "<code>": Asset } }`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AspmRegister {
    #[serde(default)]
    pub assets: BTreeMap<String, AspmAsset>,
}

/// aspm's `Asset`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AspmAsset {
    /// the key in the register names it where the asset itself does not
    #[serde(default)]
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
    pub state: AspmState,
    #[serde(default)]
    pub events: Vec<AspmEvent>,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    /// the account behind each event, in the events' order
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<String>,
    /// every other field aspm keeps (cost centre, parent, position, …),
    /// carried as it is into aspm's record
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

impl AspmAsset {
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

/// aspm's `State`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AspmState {
    Acquired,
    InService,
    Idle,
    Retired,
    Disposed,
}

/// aspm's `Event`: what happened and on which day; everything else it says
/// is carried as it is, so an event aspm adds later is taken in too. Money
/// is minor units (cents), as aspm keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AspmEvent {
    pub what: String,
    pub on: String,
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

impl AspmEvent {
    fn is_acquired(&self) -> bool {
        self.what == "acquired"
    }
}

/// A aspm date (`YYYY-MM-DD`) as midnight UTC; anything else is now.
fn day(on: &str) -> DateTime<Utc> {
    NaiveDate::parse_from_str(on.trim(), "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc())
        .unwrap_or_else(Utc::now)
}

/// The serial key of a aspm asset: its manufacturer (the field, else the
/// attribute of an older register), else the namespace `unknown`, so two
/// `unknown` serials join only each other.
pub fn aspm_serial_key(a: &AspmAsset) -> Option<IdentityKey> {
    if a.serial.trim().is_empty() {
        return None;
    }
    let mfr = Some(a.maker()).filter(|m| !m.is_empty()).unwrap_or("unknown");
    let key = IdentityKey::Serial { manufacturer: mfr.into(), serial: a.serial.clone() };
    key.validate().ok().map(|_| key)
}

/// The asum asset a aspm asset becomes: key `Code{aspm, code}`, the
/// serial as an alias, aspm's class, and the physical facet. The register
/// has known it since it was acquired: that date is its first sighting.
pub fn asset_from_aspm(a: &AspmAsset) -> Asset {
    let mut seen = ProvenanceRecord::new(DiscoverySource::Manual, Fabric::Unknown, 1.0, "aspm");
    if let Some(on) = a.events.iter().find(|e| e.is_acquired()).map(|e| &e.on) {
        if NaiveDate::parse_from_str(on.trim(), "%Y-%m-%d").is_ok() {
            seen.observed_at = day(on);
        }
    }
    let class = a.class.trim().to_string();
    let meta: std::collections::HashMap<String, String> =
        a.attrs.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut asset = Asset::new(
        IdentityKey::Code { namespace: "aspm".into(), code: a.code.clone() },
        AssetKind::Other { category: "asset".into(), kind: if class.is_empty() { "asset".into() } else { class.clone() } },
        a.name.clone(),
        AssetMeta::Other(meta),
        seen,
    )
    .with_class(class);
    if let Some(k) = aspm_serial_key(a) {
        asset.add_alias(k);
    }
    asset.facets.physical = Some(Physical {
        manufacturer: a.maker().into(),
        model: a.maker_model().into(),
        serial: a.serial.clone(),
        place: a.place.clone(),
        evidence: vec![FacetEvidence::new("aspm", 1.0)],
        ..Physical::default()
    });
    asset
}

/// aspm's property record of an asset: the asset without its events and
/// the accounts behind them (each event carries its own).
pub fn aspm_record(a: &AspmAsset) -> AsumResult<serde_json::Value> {
    let mut v = serde_json::to_value(a).map_err(backend)?;
    if let Some(o) = v.as_object_mut() {
        o.remove("events");
        o.remove("by");
    }
    Ok(v)
}

/// A aspm event as asum event data: aspm's own fields (`what`, `on`, …),
/// the asset's aspm `code`, and `n`, its place in the asset's history.
pub fn aspm_event_data(code: &str, n: usize, e: &AspmEvent) -> AsumResult<serde_json::Value> {
    let mut v = serde_json::to_value(e).map_err(backend)?;
    if let Some(o) = v.as_object_mut() {
        o.insert("code".into(), code.into());
        o.insert("n".into(), n.into());
    }
    Ok(v)
}

/// The body fields of the physical facet aspm speaks for.
const BODY: [&str; 4] = ["manufacturer", "model", "serial", "place"];

fn trimmed(v: &serde_json::Value) -> &str {
    v.as_str().map_or("", str::trim)
}

fn identities(a: &Asset) -> Vec<IdentityKey> {
    std::iter::once(a.primary_identity.clone()).chain(a.aliases.iter().cloned()).collect()
}

impl AsumStore {
    /// An asset already in the store that one of `a`'s identities names,
    /// other than `a` itself, with the key that names it.
    fn holder_of(&self, a: &Asset) -> AsumResult<Option<(Asset, IdentityKey)>> {
        for k in identities(a) {
            if let Some(h) = self.asset_by_identity(&k)? {
                if h.id != a.id {
                    return Ok(Some((h, k)));
                }
            }
        }
        Ok(None)
    }

    /// Read aspm's register file at `path` into the store (see the module
    /// doc); an asset the store holds already is brought up to date. Each
    /// new asset becomes `Code{aspm, code}` with its serial as an
    /// alias, its class, its physical facet (serial, place; meters empty),
    /// its events in order (family `aspm`, at the event's date), and a
    /// `migrated` event that keeps the stewardship fields (owner, cost,
    /// life, supplier, state, criticality, attributes).
    pub fn migrate_from_aspm(&self, path: &Path, real: bool) -> AsumResult<MigrationReport> {
        let src = |reason: String| AsumError::Source { path: path.display().to_string(), reason };
        let text = std::fs::read_to_string(path).map_err(|e| src(e.to_string()))?;
        let mut reg: AspmRegister = if text.trim().is_empty() {
            AspmRegister::default()
        } else {
            serde_json::from_str(&text).map_err(|e| src(format!("not a aspm register: {e}")))?
        };
        for (code, a) in &mut reg.assets {
            if a.code.is_empty() {
                a.code = code.clone();
            }
        }
        let mut report = self.staged(real, |v| v.aspm_in(&reg, &path.display().to_string()))?;
        report.real = real;
        report.written = if real { report.would_write } else { 0 };
        report.updated = if real { report.would_update } else { 0 };
        self.note_take_in(&report)?;
        Ok(report)
    }

    /// Keep a real run as the last take-in from its family.
    fn note_take_in(&self, r: &MigrationReport) -> AsumResult<()> {
        if !r.real {
            return Ok(());
        }
        let t = TakeIn { from: r.from.clone(), source: r.source.clone(), at: Utc::now(), read: r.read, written: r.written, updated: r.updated, already_present: r.already_present };
        self.put_document(TAKE_IN, &r.from, &t)?;
        Ok(())
    }

    /// The last real take-in from each family, oldest first.
    pub fn take_ins(&self) -> AsumResult<Vec<TakeIn>> {
        let mut v: Vec<TakeIn> = self.documents_of(TAKE_IN)?;
        v.sort_by_key(|t| t.at);
        Ok(v)
    }

    /// Append `a`'s events from place `from` on to asset `id`. The account
    /// of an event is the one aspm recorded, and none where aspm recorded
    /// none: never the account that runs the take-over.
    fn aspm_events(&self, id: &AssetId, a: &AspmAsset, from: usize) -> AsumResult<()> {
        let actor = self.writer.lock().by.take();
        let done = (|| {
            for (n, e) in a.events.iter().enumerate().skip(from) {
                let mut data = aspm_event_data(&a.code, n, e)?;
                if let Some(by) = a.by.get(n).filter(|b| !b.is_empty()) {
                    data["by"] = by.as_str().into();
                }
                self.append_event_as(id, "aspm", &e.what, day(&e.on), data)?;
            }
            Ok(())
        })();
        self.writer.lock().by = actor;
        done
    }

    /// Unite the just written `asset` with `holder`, the asset one of its
    /// keys named before; the elder keeps its id.
    fn aspm_unite(&self, asset: &Asset, holder: Option<(Asset, IdentityKey)>, code: &str, r: &mut MigrationReport) -> AsumResult<()> {
        if let Some((h, key)) = holder {
            let (keep, gone) = crate::merge::elder(&h, asset);
            let (_, cs) = self.merge_into(&keep.id, &gone.id)?;
            r.conflicts.extend(cs.into_iter().map(|c| format!("aspm:{code}: {c}")));
            r.merged.push(MergeNote { asset: format!("aspm:{code}"), into: keep.id.to_hex(), by: key.label() });
        }
        Ok(())
    }

    /// Bring `held`, the asset the store holds for the aspm asset `a`, up
    /// to date (see the module doc). `false` = the store holds it as the
    /// source has it, and nothing was written.
    fn aspm_follow(&self, held: &Asset, a: &AspmAsset, source: &str, r: &mut MigrationReport) -> AsumResult<bool> {
        let label = format!("aspm:{}", a.code);
        let record = aspm_record(a)?;
        let before = self.record(&held.id, "aspm", &a.code)?;
        // the events of it the store holds: up to the highest place
        let known = self
            .history(&held.id)?
            .iter()
            .filter(|(_, e)| e.family == "aspm" && e.data.get("code").and_then(|c| c.as_str()).is_none_or(|c| c == a.code))
            .filter_map(|(_, e)| e.data.get("n").and_then(|n| n.as_u64()))
            .max()
            .map_or(0, |n| n as usize + 1);
        if known > a.events.len() {
            r.conflicts.push(format!("{label}: the register holds {known} events of it, the source {}: none is removed", a.events.len()));
        }
        if before.as_ref() == Some(&record) && known >= a.events.len() {
            return Ok(false);
        }

        // what aspm said at the last take-over, and what it says now
        let was = before.clone().and_then(|v| serde_json::from_value::<AspmAsset>(v).ok()).map(|w| asset_from_aspm(&w));
        let now = asset_from_aspm(a);
        let mut cur = held.clone();
        let mut changed = serde_json::Map::new();
        if let Some(was) = &was {
            for (field, cur_v, was_v, now_v) in [("name", &mut cur.name, &was.name, &now.name), ("class", &mut cur.class, &was.class, &now.class)] {
                if now_v.is_empty() || *now_v == *cur_v {
                    continue;
                }
                if *cur_v == *was_v {
                    changed.insert(field.into(), serde_json::json!({ "from": cur_v, "to": now_v }));
                    *cur_v = now_v.clone();
                } else if was_v != now_v {
                    r.conflicts.push(format!("{label}: {field}: {cur_v} kept, {now_v} of aspm not taken"));
                }
            }
            if changed.contains_key("class") && cur.kind == was.kind {
                cur.kind = now.kind.clone();
            }
            if cur.meta == was.meta && cur.meta != now.meta {
                cur.meta = now.meta.clone();
                changed.insert("attrs".into(), serde_json::json!(a.attrs));
            }
        }

        // the body: a stored value is aspm's own where it is what aspm said before
        let body_of = |x: &Asset| serde_json::to_value(x.facets.physical.clone().unwrap_or_default()).map_err(backend);
        let stored = body_of(held)?;
        let said = was.as_ref().map(body_of).transpose()?;
        let mut feed = Feed { collector: "migrate".into(), ..Feed::default() };
        for f in BODY {
            let key = format!("physical.{f}");
            feed.sources.insert(key.clone(), source.to_string());
            if said.as_ref().is_some_and(|w| !trimmed(&stored[f]).is_empty() && same_value(f, &stored[f], &w[f])) {
                feed.own.insert(key);
            }
        }
        let mut incoming = now.clone();
        incoming.id = held.id;
        let guarded = self.guard(&mut incoming, held, &feed)?;
        let says = body_of(&now)?;
        let mut body = stored.clone();
        let mut set = serde_json::Map::new();
        for f in BODY {
            let key = format!("physical.{f}");
            let (old, new) = (&stored[f], &says[f]);
            if guarded.held.contains(&key) {
                r.conflicts.push(format!("{label}: {key}: {old} kept, {new} of aspm held back"));
            } else if !trimmed(new).is_empty() {
                if !same_value(f, old, new) {
                    changed.insert(key, serde_json::json!({ "from": old, "to": new }));
                    body[f] = new.clone();
                    set.insert(f.into(), new.clone());
                }
            } else if !trimmed(old).is_empty() && feed.own.contains(&key) {
                // aspm took its word back
                changed.insert(key, serde_json::json!({ "from": old, "to": "" }));
                body[f] = "".into();
            }
        }
        let mut body: Physical = serde_json::from_value(body).map_err(backend)?;
        if !body.evidence.iter().any(|e| e.family == "aspm") {
            body.evidence.push(FacetEvidence::new("aspm", 1.0));
        }
        cur.facets.physical = Some(body);

        // the serial the body names now is a key of the asset
        let mut holder = None;
        if changed.contains_key("physical.serial") || changed.contains_key("physical.manufacturer") {
            if let Some(key) = crate::facets::serial_key(&cur.facets) {
                holder = self.asset_by_identity(&key)?.filter(|h| h.id != cur.id).map(|h| (h, key.clone()));
                cur.add_alias(key);
            }
        }

        if cur != *held {
            self.write_asset(&cur)?;
            self.note_writers(&cur.id, "physical", &serde_json::Value::Object(set), &["aspm".to_string()], source, &guarded.held)?;
        }
        self.queue_reviews(&cur.id, &guarded.reviews)?;
        self.aspm_events(&cur.id, a, known)?;
        if before.as_ref() != Some(&record) {
            self.put_record(&cur.id, "aspm", &a.code, &record)?;
        }
        if !changed.is_empty() {
            self.append_event_as(
                &cur.id,
                "asum",
                "refreshed",
                Utc::now(),
                serde_json::json!({ "from": "aspm", "source": source, "code": a.code, "changed": changed }),
            )?;
        }
        self.aspm_unite(&cur, holder, &a.code, r)?;
        Ok(true)
    }

    fn aspm_in(&self, reg: &AspmRegister, source: &str) -> AsumResult<MigrationReport> {
        let mut r = MigrationReport { from: "aspm".into(), source: source.into(), ..Default::default() };
        for a in reg.assets.values() {
            r.read += 1;
            let asset = asset_from_aspm(a);
            let held = match self.asset_by_identity(&asset.primary_identity)? {
                Some(h) => Some(h),
                None => self.read_asset(&asset.id)?,
            };
            if let Some(held) = held {
                if self.aspm_follow(&held, a, source, &mut r)? {
                    r.would_update += 1;
                } else {
                    r.already_present += 1;
                }
                continue;
            }
            let holder = self.holder_of(&asset)?;
            let id = asset.id;
            self.write_asset(&asset)?;
            self.aspm_events(&id, a, 0)?;
            self.put_record(&id, "aspm", &a.code, &aspm_record(a)?)?;
            let bought = a.events.iter().find(|e| e.is_acquired());
            let said = |field: &str| bought.and_then(|e| e.rest.get(field));
            let cost = said("cost").and_then(|v| v.as_i64());
            let life_years = said("life_years").and_then(|v| v.as_u64()).unwrap_or(0);
            let supplier = said("supplier").and_then(|v| v.as_str()).unwrap_or_default();
            self.append_event_as(
                &id,
                "asum",
                "migrated",
                Utc::now(),
                serde_json::json!({
                    "from": "aspm",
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
            self.aspm_unite(&asset, holder, &a.code, &mut r)?;
        }
        Ok(r)
    }

    /// Copy the assets and relationships of the old asim store at `path`
    /// into this store (see the module doc). Assets keep their `AssetId`;
    /// the class and the facets their old kind implies are set only where
    /// the asset has none. The CI record (with its status) and the
    /// register record (with its lifecycle and its trail) come along.
    pub fn migrate_from_asim(&self, path: &Path, real: bool) -> AsumResult<MigrationReport> {
        let src = |reason: String| AsumError::Source { path: path.display().to_string(), reason };
        if !path.is_file() {
            return Err(src("no such store file".into()));
        }
        // never the source itself: redb may write on open
        let tmp = tempfile::tempdir().map_err(|e| src(e.to_string()))?;
        let copy = tmp.path().join("asim.redb");
        std::fs::copy(path, &copy).map_err(|e| src(e.to_string()))?;
        let old = AsumStore::open(&copy).map_err(|e| src(format!("not an asim store: {e}")))?;
        let mut report = self.staged(real, |v| v.asim_in(&old, &path.display().to_string()))?;
        report.real = real;
        report.written = if real { report.would_write } else { 0 };
        self.note_take_in(&report)?;
        Ok(report)
    }

    fn asim_in(&self, old: &AsumStore, source: &str) -> AsumResult<MigrationReport> {
        let mut r = MigrationReport { from: "asim".into(), source: source.into(), ..Default::default() };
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
                let ev = serde_json::to_value(FacetEvidence::new("asim", 0.5)).map_err(backend)?;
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
                "asum",
                "migrated",
                Utc::now(),
                serde_json::json!({
                    "from": "asim",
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

    const ASPM: &str = r#"{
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

    fn aspm_file(dir: &Path) -> std::path::PathBuf {
        let p = dir.join("assets.json");
        std::fs::write(&p, ASPM).unwrap();
        p
    }

    #[test]
    fn the_aspm_register_migrates_once_and_its_source_stays() {
        let dir = tempfile::tempdir().unwrap();
        let src = aspm_file(dir.path());
        let s = AsumStore::open(dir.path().join("u.redb")).unwrap();

        let dry = s.migrate_from_aspm(&src, false).unwrap();
        assert_eq!((dry.read, dry.would_write, dry.written, dry.already_present), (2, 2, 0, 0));
        assert_eq!(s.stats().unwrap().asset_count, 0, "a dry run writes nothing");

        let real = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!((real.read, real.would_write, real.written), (2, 2, 2));
        let pump = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        assert_eq!(pump.class, "pump");
        let p = pump.facets.physical.as_ref().unwrap();
        assert_eq!((p.serial.as_str(), p.place.as_str(), p.manufacturer.as_str()), ("S-1", "hall 1", "KSB"));
        assert!(p.meters.is_empty());
        assert_eq!(s.by_serial("KSB", "S1").unwrap().unwrap().id, pump.id, "the serial is an alias");
        let ev = s.events(&pump.id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["acquired", "state-changed", "moved", "migrated"]);
        assert!(ev[..3].iter().all(|e| e.family == "aspm"));
        assert_eq!(ev[0].at.format("%Y-%m-%d").to_string(), "2019-03-01");
        assert_eq!(ev[0].data["cost"], 1400000);
        assert_eq!(ev[3].data["owner"], "CC-42");
        assert_eq!(ev[3].data["cost_minor"], 1400000);
        assert_eq!((ev[2].data["code"].as_str(), ev[2].data["n"].as_u64()), (Some("PMP-01"), Some(2)));
        let rec = s.record(&pump.id, "aspm", "PMP-01").unwrap().unwrap();
        assert_eq!((rec["owner"].as_str(), rec["state"].as_str()), (Some("CC-42"), Some("in-service")));
        assert!(rec.get("events").is_none());
        // the van has no serial and no physical serial key
        let van = s.by_code("aspm", "VAN-01").unwrap().unwrap();
        assert!(van.aliases.is_empty());

        let again = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!((again.read, again.would_write, again.written, again.already_present), (2, 0, 0, 2), "a second run writes nothing");
        assert_eq!(s.events(&pump.id).unwrap().len(), 4, "no event twice");
        assert_eq!(std::fs::read_to_string(&src).unwrap(), ASPM, "the source is unchanged");
    }

    #[test]
    fn a_aspm_asset_with_a_known_serial_merges_into_the_stored_one() {
        let dir = tempfile::tempdir().unwrap();
        let src = aspm_file(dir.path());
        let s = store();
        let mut seen = host("pump-ctl.example.com", "pump controller");
        seen.add_alias(IdentityKey::Serial { manufacturer: "ksb".into(), serial: "s1".into() });
        let sid = seen.id;
        s.put_asset(seen).unwrap();
        let r = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!(r.merged.len(), 1);
        let pump = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        assert_eq!(r.merged[0].into, pump.id.to_hex());
        assert_ne!(pump.id, sid, "the register has known the pump since 2019: its id is kept");
        assert_eq!(pump.first_seen.format("%Y-%m-%d").to_string(), "2019-03-01");
        assert!(s.get_asset(&sid).unwrap().is_none(), "the controller is part of the pump now");
        assert_eq!(s.asset_by_identity(&IdentityKey::Fqdn { name: "pump-ctl.example.com".into() }).unwrap().unwrap().id, pump.id);
        assert!(pump.has_facet(FacetKind::Physical));
        let again = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!((again.would_write, again.already_present, again.merged.len()), (0, 2, 0));
    }

    #[test]
    fn the_maker_every_event_and_every_field_of_aspms_own_register_come_along() {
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
        assert_eq!(s.migrate_from_aspm(&src, true).unwrap().written, 1);
        let a = s.by_serial("KSB", "K-1").unwrap().unwrap();
        let p = a.facets.physical.as_ref().unwrap();
        assert_eq!((p.manufacturer.as_str(), p.model.as_str()), ("KSB", "CP 80"));
        let ev = s.events(&a.id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["acquired", "criticality-set", "not-yet-known", "migrated"]);
        assert_eq!(ev[0].data["foreign"]["currency"], "USD");
        assert_eq!((ev[0].data["by"].as_str(), ev[1].data.get("by"), ev[2].data["by"].as_str()), (Some("ann"), None, Some("bob")));
        assert_eq!((ev[1].data["why"].as_str(), ev[2].data["detail"].as_i64()), (Some("single line"), Some(7)));
        assert_eq!((ev[3].data["cost_minor"].as_i64(), ev[3].data["model"].as_str()), (Some(1400000), Some("CP 80")));
        let rec = s.record(&a.id, "aspm", "P-1").unwrap().unwrap();
        assert_eq!((rec["cost_centre"].as_str(), rec["parent"].as_str(), rec["model"].as_str()), (Some("CC-9"), Some("LINE"), Some("CP 80")));
        assert!(rec.get("events").is_none() && rec.get("by").is_none());
    }

    /// The register file after aspm went on working: the pump renamed,
    /// moved to hall 2 (one more event, by `bob`) and filed under a cost
    /// centre; the van as it was.
    fn aspm_file_later(dir: &Path) -> std::path::PathBuf {
        let mut v: serde_json::Value = serde_json::from_str(ASPM).unwrap();
        let pump = &mut v["assets"]["PMP-01"];
        pump["name"] = "feed pump 1".into();
        pump["place"] = "hall 2".into();
        pump["cost_centre"] = "CC-9".into();
        pump["events"].as_array_mut().unwrap().push(serde_json::json!({ "what": "moved", "on": "2021-05-01", "from": "hall 1", "to": "hall 2" }));
        pump["by"] = serde_json::json!(["", "", "", "bob"]);
        let p = dir.join("assets.json");
        std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
        p
    }

    #[test]
    fn a_further_run_brings_a_taken_over_asset_up_to_date() {
        let dir = tempfile::tempdir().unwrap();
        let src = aspm_file(dir.path());
        let s = AsumStore::open(dir.path().join("u.redb")).unwrap();
        s.migrate_from_aspm(&src, true).unwrap();
        let van = s.by_code("aspm", "VAN-01").unwrap().unwrap();
        let first = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        let src = aspm_file_later(dir.path());
        let later = std::fs::read_to_string(&src).unwrap();

        // the dry run says what the real run does, and writes nothing
        let dry = s.migrate_from_aspm(&src, false).unwrap();
        assert_eq!((dry.read, dry.would_write, dry.would_update, dry.updated, dry.already_present), (2, 0, 1, 0, 1));
        assert_eq!(s.by_code("aspm", "PMP-01").unwrap().unwrap(), first, "a dry run writes nothing");
        assert_eq!(s.events(&first.id).unwrap().len(), 4);

        let real = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!((real.read, real.would_write, real.written, real.would_update, real.updated, real.already_present), (2, 0, 0, 1, 1, 1));
        assert_eq!((&real.merged, &real.conflicts), (&dry.merged, &dry.conflicts));
        let pump = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        assert_eq!(pump.id, first.id);
        let p = pump.facets.physical.as_ref().unwrap();
        assert_eq!((p.place.as_str(), p.serial.as_str(), p.manufacturer.as_str()), ("hall 2", "S-1", "KSB"), "the place aspm says now");
        assert_eq!(p.evidence.len(), 1, "aspm's evidence is there once");
        assert_eq!(pump.name, "feed pump 1");
        assert_eq!((pump.first_seen, pump.provenance.len()), (first.first_seen, first.provenance.len()));
        let ev = s.events(&pump.id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["acquired", "state-changed", "moved", "migrated", "moved", "refreshed"]);
        let of_aspm: Vec<_> = ev.iter().filter(|e| e.family == "aspm").collect();
        assert_eq!(of_aspm.iter().map(|e| e.data["n"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 1, 2, 3], "the new event, and no event twice");
        assert_eq!((of_aspm[3].data["to"].as_str(), of_aspm[3].data["by"].as_str(), of_aspm[3].at.format("%Y-%m-%d").to_string().as_str()), (Some("hall 2"), Some("bob"), "2021-05-01"));
        assert_eq!(ev[5].data["changed"]["physical.place"], serde_json::json!({ "from": "hall 1", "to": "hall 2" }));
        assert_eq!(ev[5].data["changed"]["name"]["to"], "feed pump 1");
        let rec = s.record(&pump.id, "aspm", "PMP-01").unwrap().unwrap();
        assert_eq!((rec["place"].as_str(), rec["cost_centre"].as_str(), rec["name"].as_str()), (Some("hall 2"), Some("CC-9"), Some("feed pump 1")));
        assert_eq!(s.by_code("aspm", "VAN-01").unwrap().unwrap(), van, "the unchanged asset is not written");
        assert_eq!(s.events(&van.id).unwrap().len(), 2);

        // a third run finds nothing new
        let third = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!((third.would_write, third.would_update, third.updated, third.already_present), (0, 0, 0, 2));
        assert_eq!(s.by_code("aspm", "PMP-01").unwrap().unwrap(), pump);
        assert_eq!(s.events(&pump.id).unwrap(), ev);
        assert_eq!(std::fs::read_to_string(&src).unwrap(), later, "the source is unchanged");
    }

    #[test]
    fn what_other_families_fed_in_survives_a_further_run() {
        let dir = tempfile::tempdir().unwrap();
        let src = aspm_file(dir.path());
        let s = store();
        // discovery knows the pump's controller by the same serial
        let mut seen = host("pump-ctl.example.com", "pump controller");
        seen.add_alias(IdentityKey::Serial { manufacturer: "ksb".into(), serial: "s1".into() });
        seen.facets.ensure(FacetKind::Compute);
        seen.tags.insert("zone=a".into());
        s.put_asset(seen).unwrap();
        assert_eq!(s.migrate_from_aspm(&src, true).unwrap().merged.len(), 1);
        let pump = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        // another family says how heavy it is and reads a meter
        s.set_facet(&pump.id, FacetKind::Physical, serde_json::json!({ "mass_kg": 120.0, "meters": { "hours": 4100.0 } }), FacetEvidence::new("plnt", 0.9)).unwrap();
        s.put_record(&pump.id, "plnt", "PMP-01", &serde_json::json!({ "line": "L1" })).unwrap();
        let before = s.by_code("aspm", "PMP-01").unwrap().unwrap();

        let r = s.migrate_from_aspm(&aspm_file_later(dir.path()), true).unwrap();
        assert_eq!((r.updated, r.already_present, r.merged.len()), (1, 1, 0));
        assert!(r.conflicts.is_empty(), "{:?}", r.conflicts);
        let after = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        let p = after.facets.physical.as_ref().unwrap();
        assert_eq!((p.place.as_str(), p.mass_kg, p.meters.get("hours").copied()), ("hall 2", Some(120.0), Some(4100.0)));
        assert_eq!(p.evidence.iter().map(|e| e.family.as_str()).collect::<Vec<_>>(), before.facets.physical.as_ref().unwrap().evidence.iter().map(|e| e.family.as_str()).collect::<Vec<_>>());
        assert!(after.has_facet(FacetKind::Compute), "the discovered facet stays");
        assert_eq!((&after.aliases, &after.tags, after.provenance.len()), (&before.aliases, &before.tags, before.provenance.len()));
        assert_eq!(s.asset_by_identity(&IdentityKey::Fqdn { name: "pump-ctl.example.com".into() }).unwrap().unwrap().id, after.id);
        assert_eq!(s.record(&after.id, "plnt", "PMP-01").unwrap().unwrap()["line"], "L1");
        let whats: Vec<_> = s.history(&after.id).unwrap().into_iter().filter(|(_, e)| e.family == "aspm" && e.what != "facet-set").map(|(_, e)| e.data["n"].as_u64()).collect();
        assert_eq!(whats, [Some(0), Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn a_place_another_family_wrote_is_kept_and_aspms_waits_for_review() {
        let dir = tempfile::tempdir().unwrap();
        let s = store();
        s.migrate_from_aspm(&aspm_file(dir.path()), true).unwrap();
        let pump = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        // the plant moved it to the workshop
        s.set_facet(&pump.id, FacetKind::Physical, serde_json::json!({ "place": "workshop" }), FacetEvidence::new("plnt", 0.9)).unwrap();
        let src = aspm_file_later(dir.path());
        let dry = s.migrate_from_aspm(&src, false).unwrap();
        assert!(s.reviews(false).unwrap().is_empty(), "a dry run queues nothing");
        let r = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!(r.updated, 1);
        assert_eq!(r.conflicts, dry.conflicts);
        assert!(r.conflicts.len() == 1 && r.conflicts[0].contains("physical.place") && r.conflicts[0].contains("workshop"), "{:?}", r.conflicts);
        let after = s.by_code("aspm", "PMP-01").unwrap().unwrap();
        assert_eq!(after.facets.physical.as_ref().unwrap().place, "workshop", "the stored value stays");
        assert_eq!(after.name, "feed pump 1", "what is aspm's own follows");
        let reviews = s.reviews(false).unwrap();
        assert_eq!((reviews.len(), reviews[0].field.as_str(), reviews[0].discovered.as_str()), (1, "place", Some("hall 2")));
        // the record and the event came along; the next run writes nothing and asks nothing again
        assert_eq!(s.record(&after.id, "aspm", "PMP-01").unwrap().unwrap()["place"], "hall 2");
        let n = s.events(&after.id).unwrap().len();
        let again = s.migrate_from_aspm(&src, true).unwrap();
        assert_eq!((again.updated, again.already_present), (0, 2));
        assert_eq!(s.events(&after.id).unwrap().len(), n);
    }

    #[test]
    fn a_new_serial_becomes_a_key_and_an_account_is_only_the_one_aspm_named() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("register.json");
        // the asset does not repeat its code: the key names it
        let mut v = serde_json::json!({ "format": 1, "assets": { "P-1": {
            "name": "pump", "class": "pump", "serial": "K-1", "manufacturer": "KSB", "state": "acquired",
            "events": [ { "what": "acquired", "on": "2021-03-01", "cost": 100, "life_years": 5, "supplier": "" } ]
        } } });
        std::fs::write(&src, v.to_string()).unwrap();
        let s = store();
        s.set_actor("carl");
        assert_eq!(s.migrate_from_aspm(&src, true).unwrap().written, 1);
        let a = s.by_code("aspm", "P-1").unwrap().unwrap();
        let ev = s.events(&a.id).unwrap();
        assert_eq!(ev[0].data.get("by"), None, "aspm named no account: the one that runs the take-over is not it");
        assert_eq!(ev[1].data["by"], "carl", "the take-over itself is carl's");

        let p = &mut v["assets"]["P-1"];
        p["serial"] = "K-2".into();
        p["class"] = "feed-pump".into();
        p["events"].as_array_mut().unwrap().push(serde_json::json!({ "what": "described", "on": "2022-01-01", "serial": "K-2" }));
        p["by"] = serde_json::json!(["", "dora"]);
        std::fs::write(&src, v.to_string()).unwrap();
        assert_eq!(s.migrate_from_aspm(&src, true).unwrap().updated, 1);
        let b = s.by_serial("KSB", "K-2").unwrap().unwrap();
        assert_eq!((b.id, b.class.as_str(), b.facets.physical.as_ref().unwrap().serial.as_str()), (a.id, "feed-pump", "K-2"));
        assert_eq!(b.kind, AssetKind::Other { category: "asset".into(), kind: "feed-pump".into() });
        let ev = s.events(&a.id).unwrap();
        assert_eq!((ev[2].what.as_str(), ev[2].data["by"].as_str(), ev[2].data["n"].as_u64()), ("described", Some("dora"), Some(1)));
    }

    #[test]
    fn a_broken_aspm_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.json");
        std::fs::write(&p, "{ not json").unwrap();
        assert!(matches!(store().migrate_from_aspm(&p, false), Err(AsumError::Source { .. })));
        assert!(matches!(store().migrate_from_aspm(&dir.path().join("none.json"), false), Err(AsumError::Source { .. })));
    }

    fn sha(p: &Path) -> Vec<u8> {
        std::fs::read(p).unwrap()
    }

    #[test]
    fn the_asim_store_migrates_with_its_ids_records_and_relationships() {
        let dir = tempfile::tempdir().unwrap();
        let old_path = dir.path().join("asim.redb");
        let (hid, did, nid);
        {
            // an asim store as asim wrote it: no classes, no facets
            let old = AsumStore::open(&old_path).unwrap();
            let h = host("host.example.com", "host");
            let d = host("db.example.com", "db");
            let n = thing("nic-1");
            hid = h.id;
            did = d.id;
            nid = n.id;
            old.ingest(vec![h, d, n], vec![Relationship::new(did, hid, RelationshipKind::HostedOn, sighting())]).unwrap();
            old.wait(old.register.transition(&hid, asfm_asset::Lifecycle::Ordered)).unwrap();
            let mut ci = old.wait(old.cmdb.get_ci(&hid)).unwrap().unwrap();
            ci.status = icsf_configuration::CiStatus::Degraded;
            old.wait(old.cmdb.upsert_ci(&ci)).unwrap();
        }
        let before = sha(&old_path);
        let s = AsumStore::open(dir.path().join("u.redb")).unwrap();

        let dry = s.migrate_from_asim(&old_path, false).unwrap();
        assert_eq!((dry.read, dry.would_write, dry.relationships_would_write), (3, 3, 1));
        assert_eq!(s.stats().unwrap().asset_count, 0);

        let real = s.migrate_from_asim(&old_path, true).unwrap();
        assert_eq!((real.read, real.written, real.relationships_would_write), (3, 3, 1));
        let h = s.get_asset(&hid).unwrap().unwrap();
        assert_eq!(h.class, "server", "the class the old kind stands for");
        assert_eq!(h.facets.present(), [FacetKind::Physical, FacetKind::Compute, FacetKind::Software]);
        assert_eq!(h.facets.physical.as_ref().unwrap().evidence[0].family, "asim");
        assert!(s.get_asset(&nid).unwrap().unwrap().facets.is_empty(), "an Other kind implies no facet");
        assert_eq!(s.relationships_from(&did).unwrap().len(), 1);
        assert_eq!(s.wait(s.register.get(&hid)).unwrap().unwrap().lifecycle, asfm_asset::Lifecycle::Ordered, "the register record comes along");
        assert_eq!(s.wait(s.cmdb.get_ci(&hid)).unwrap().unwrap().status, icsf_configuration::CiStatus::Degraded, "the CI record comes along");
        // taken in, then the relationship that came along (an event of its own)
        let what = s.events(&hid).unwrap().iter().map(|e| e.what.clone()).collect::<Vec<_>>();
        assert_eq!(what[what.len() - 2..], ["migrated", "related"], "{what:?}");

        let again = s.migrate_from_asim(&old_path, true).unwrap();
        assert_eq!((again.would_write, again.already_present, again.relationships_would_write, again.relationships_already_present), (0, 3, 0, 1));
        assert_eq!(sha(&old_path), before, "the source is unchanged");
    }

    #[test]
    fn a_class_and_facets_already_set_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old_path = dir.path().join("asim.redb");
        let vid;
        {
            let old = AsumStore::open(&old_path).unwrap();
            let mut v = host("vm.example.com", "vm").with_class("vm");
            v.facets.ensure(FacetKind::Compute);
            vid = v.id;
            old.ingest(vec![v], vec![]).unwrap();
        }
        let s = store();
        s.migrate_from_asim(&old_path, true).unwrap();
        let v = s.get_asset(&vid).unwrap().unwrap();
        assert_eq!(v.class, "vm");
        assert_eq!(v.facets.present(), [FacetKind::Compute]);
        assert!(matches!(s.migrate_from_asim(&dir.path().join("none.redb"), false), Err(AsumError::Source { .. })));
    }

    #[test]
    fn a_real_take_in_is_kept_and_a_dry_run_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("register.json");
        std::fs::write(&p, r#"{"assets":{"PMP-01":{"name":"pump","class":"pump","state":"in-service"}}}"#).unwrap();
        let s = store();
        s.migrate_from_aspm(&p, false).unwrap();
        assert!(s.take_ins().unwrap().is_empty(), "a dry run is no take-in");
        s.migrate_from_aspm(&p, true).unwrap();
        let t = s.take_ins().unwrap();
        assert_eq!((t.len(), t[0].from.as_str(), t[0].written), (1, "aspm", 1));
        s.migrate_from_aspm(&p, true).unwrap();
        let again = s.take_ins().unwrap();
        assert_eq!((again.len(), again[0].written, again[0].already_present), (1, 0, 1), "the last one, not a list");
        assert!(again[0].at >= t[0].at);
    }
}
