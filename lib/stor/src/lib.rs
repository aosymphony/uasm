//! # asum-lib-stor — the one asset register
//!
//! The store started as a copy of `asim-lib-stor-prs` (asim's OneStore)
//! and keeps its behaviour and its tests.
//! It is the production [`AssetStore`] backend: full fndn `Asset`s and
//! `Relationship`s persisted over the KvStore surface (embedded redb or
//! TiKV) and the fndn graph database.
//!
//! On every write of an asset two per-discipline **records** are kept
//! beside it:
//!
//! - the **CI record** (icsf): `Ci::from_asset` upserted into the CMDB
//!   graph (`cmdb.*` column families), so impact analysis works at once;
//! - the **register record** (asfm): `ManagedAsset::for_asset` adopted
//!   into the register only if absent, so re-discovery never resets a
//!   lifecycle.
//!
//! The word "facet" is reserved for what an asset is made of
//! (`Asset.facets`: physical, compute, software, connectivity, data,
//! autonomy). The CI record and the register record are records.
//!
//! What asum adds to the copied store:
//!
//! - an append-only **event log** per asset ([`events`]), in its own
//!   column family `uasm.events`; nothing in it is ever edited or deleted;
//! - facets and classes: [`AsumStore::set_facet`], [`AsumStore::set_class`]
//!   and [`AsumStore::gaps`] ([`facets`]);
//! - lookup by register code and by serial through the identity index
//!   ([`AsumStore::by_code`], [`AsumStore::by_serial`]);
//! - [`AsumStore::merge_by_serial`] ([`merge`]): assets that share a
//!   serial become one;
//! - contracts, warranties and leases over assets ([`contracts`]), what
//!   assets cost and are worth ([`costs`]);
//! - owner, lifecycle and the audit of the register against discovery
//!   ([`manage`]);
//! - the migration of the aspm register and the asim store ([`migrate`]).
//!
//! Column-family groups in one file: `iasp.assets` (raw records),
//! `iasp.identity` (identity index), `iasp.rels` (relationships),
//! `cmdb.*` (CI records), `iasf.assets` (register records),
//! `uasm.events` (the event log) and `uasm.records` (the records a
//! feeding family keeps, see [`records`]).
//! The `iasp.*` names are kept, so an asim store reads as a asum store.
//!
//! The trait is synchronous; an internal current-thread tokio runtime
//! bridges to the async kv and graph layers.

#![forbid(unsafe_code)]

use fndn_kv_stor_prs::{ColumnFamily, KvStore, ScanRange};
use asfm_asset::ManagedAsset;
use ifas_entity::store::AssetStore;
use ifas_entity::{
    Asset, AssetError, AssetId, AssetQuery, AssetResult, IdentityKey, IoDirection, Relationship,
    RelationshipKind, StoreStats, TraversalQuery,
};
use asfm_graph_stor_prs::GraphStore;
use asfm_stor_prs::AssetRegisterStore;
use icsf_configuration::Ci;
use icsf_stor_prs::CmdbStore;
use parking_lot::Mutex;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod byhand;
pub mod classes;
pub mod cobie;
pub mod contracts;
pub mod costs;
pub mod documents;
pub mod eol;
pub mod events;
pub mod facets;
pub mod guard;
pub mod manage;
pub mod merge;
pub mod query;
pub mod migrate;
pub mod models;
pub mod places;
pub mod reconcile;
pub mod records;
pub mod renamed_families;
pub mod rules;
pub mod servicemap;
pub mod shared;
pub mod sightings;
pub mod split;
pub mod staged;
pub mod subscriptions;
pub mod table;
#[cfg(test)]
mod prim_roots_diff;

/// The asset model the store holds (fndn `fndn-asset-entity`), for the
/// feeding families.
pub use ifas_entity;
/// How an asset leaves: the request and the record of a disposal.
pub use asfm_stor_prs::disposal;
pub use events::{AssetEvent, Sealed, Verdict};
pub use facets::{merge_json, AssetGap};
pub use guard::{Feed, Guarded, Review};
pub use manage::{Act, Audit, AuditRow};
pub use merge::MergeGroup;
pub use reconcile::{Decision, Reconciliation};
pub use migrate::MigrationReport;

/// Why a asum operation said no.
#[derive(Debug, thiserror::Error)]
pub enum AsumError {
    #[error(transparent)]
    Asset(#[from] AssetError),
    /// No asset answers to the key.
    #[error("no asset {0}")]
    NotFound(String),
    /// A facet value does not fit the facet's shape.
    #[error("facet {facet}: {reason}")]
    BadFacet { facet: String, reason: String },
    /// A rule of the register says no; nothing was written.
    #[error("{0}")]
    Refused(String),
    /// A migration source cannot be read.
    #[error("{path}: {reason}")]
    Source { path: String, reason: String },
}

pub type AsumResult<T> = Result<T, AsumError>;

pub(crate) fn backend<E: std::fmt::Display>(e: E) -> AssetError {
    AssetError::Backend(e.to_string())
}

fn kind_label(kind: RelationshipKind) -> String {
    serde_json::to_string(&kind).expect("RelationshipKind serializes").trim_matches('"').to_string()
}

/// Drop a store runtime from EITHER context. Dropping a tokio runtime
/// blocks on its shutdown, which panics inside an async context — the
/// same bridge `wait` uses applies to the drop itself.
fn dispose_runtime(rt: tokio::runtime::Runtime) {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::task::block_in_place(|| drop(rt));
    } else {
        drop(rt);
    }
}

/// The family's settings file under `$AO_HOME`: where `aoex cfgs set key
/// asum.storage.register …` writes (the catalogue `specs/configs/settings.yaml`).
pub const SETTINGS_FILE: &str = "config/asum/asum.env";

/// The store a caller opens by default: `$AO_ASUM_STORAGE_REGISTER` (the environment,
/// else its line in `$AO_HOME/config/asum/asum.env`), else
/// `$AO_DATA/asum/asum.redb` (`fndn_prim::place`: an unset `$AO_DATA` reads as `/dat/ao`, under a test as its scratch).
/// Nothing in this library calls it on its own: a caller asks for it.
pub fn default_path() -> PathBuf {
    let k = "AO_ASUM_STORAGE_REGISTER";
    let named = std::env::var(k).ok().filter(|v| !v.is_empty()).or_else(|| {
        let home = fndn_prim::place::home_given(&|k| std::env::var(k).ok())?;
        env_file_value(&PathBuf::from(home).join(SETTINGS_FILE), k)
    });
    match named {
        Some(v) => PathBuf::from(v),
        None => {
            let data = fndn_prim::place::Roots::now().data().to_string_lossy().into_owned();
            PathBuf::from(data).join("asum").join("asum.redb")
        }
    }
}

/// Is the register at `path` one the nodes hold together, not a file?
pub fn is_shared(path: &std::path::Path) -> bool {
    fndn_prim::shared::holds(path).unwrap_or(false)
}

/// Is there a register at `path` — as a file, or among the nodes? A store
/// that does not answer counts as there: the opening says what is wrong.
pub fn is_there(path: &std::path::Path) -> bool {
    fndn_prim::shared::exists(path).unwrap_or(true)
}

/// A variable's value in an environment file (`NAME=…` or `export
/// NAME=…`; the last active line wins, quotes stripped, comments skipped,
/// empty = not set).
pub fn env_file_value(file: &std::path::Path, name: &str) -> Option<String> {
    // the fleet's one env dialect (fndn_prim::read: the last assignment wins,
    // matched quotes only, `export `, an inline ` #` comment)
    fndn_prim::read::env_value(file, name).filter(|v| !v.is_empty())
}

/// Who writes: the family an event names, and the account behind it.
/// The marks of the steps whose work is in the register ([`AsumStore::once`]).
const ONCE: &str = "once";

#[derive(Debug, Clone)]
pub(crate) struct Writer {
    pub family: String,
    pub by: Option<String>,
}

/// The one asset register.
pub struct AsumStore {
    pub(crate) kv: Arc<dyn KvStore>,
    /// Raw `Asset` records: AssetId → JSON.
    assets: ColumnFamily,
    /// Identity index: canonical identity string → AssetId bytes.
    identity: ColumnFamily,
    /// Relationship records: from ‖ to ‖ kind-label → JSON.
    rels: ColumnFamily,
    /// The event log: AssetId ‖ seq (u64, big-endian) → JSON.
    pub(crate) events: ColumnFamily,
    /// The asset as each event left it: AssetId ‖ seq → JSON (`null` once
    /// it is retired or merged away) ([`events`]).
    pub(crate) states: ColumnFamily,
    pub(crate) cmdb: CmdbStore,
    pub(crate) register: AssetRegisterStore,
    /// Direct handle on the CMDB graph namespace (edge removal).
    graph: GraphStore,
    pub(crate) writer: Mutex<Writer>,
    /// The per-discipline records: AssetId ‖ discipline ‖ 0 ‖ key → JSON.
    pub(crate) records: ColumnFamily,
    /// The register's own documents: kind ‖ 0 ‖ id → JSON ([`documents`]).
    pub(crate) documents: ColumnFamily,
    /// How many sightings a record keeps ([`sightings`]).
    pub(crate) sightings_kept: usize,
    /// `true` for a staging view: a nested [`AsumStore::atomically`] runs
    /// inside the transaction it is already in.
    in_txn: bool,
    /// `Some` for the store's whole life; taken by `Drop` so the
    /// runtime can be disposed context-safely (see [`dispose_runtime`]).
    rt: Option<tokio::runtime::Runtime>,
}

impl Drop for AsumStore {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            dispose_runtime(rt);
        }
    }
}

impl AsumStore {
    /// Drive a store future to completion from EITHER context: plain
    /// sync callers use the internal runtime directly; callers already
    /// inside a (multi-thread) tokio runtime — e.g. ao-disc's async
    /// discovery streaming through `StreamingSink` — are bridged via
    /// `block_in_place` so the worker thread may block safely.
    pub(crate) fn wait<F: std::future::Future>(&self, fut: F) -> F::Output {
        let rt = self.rt.as_ref().expect("runtime lives until Drop");
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| rt.block_on(fut))
        } else {
            rt.block_on(fut)
        }
    }

    /// Open over an existing kv backend.
    pub fn new(kv: Arc<dyn KvStore>) -> AssetResult<Self> {
        let assets = kv.cf("iasp.assets").map_err(backend)?;
        let identity = kv.cf("iasp.identity").map_err(backend)?;
        let rels = kv.cf("iasp.rels").map_err(backend)?;
        // the tables keep the names they were made with (RENAME-KEEP: a register that exists is read by them)
        let events = kv.cf("uasm.events").map_err(backend)?;
        let states = kv.cf("uasm.states").map_err(backend)?;
        let records = kv.cf("uasm.records").map_err(backend)?;
        let documents = kv.cf("uasm.documents").map_err(backend)?;
        let cmdb = CmdbStore::new(kv.clone()).map_err(backend)?;
        let register = AssetRegisterStore::new(kv.clone()).map_err(backend)?;
        let graph = GraphStore::new(kv.clone(), "cmdb").map_err(backend)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(backend)?;
        Ok(Self {
            kv,
            assets,
            identity,
            rels,
            events,
            states,
            cmdb,
            register,
            graph,
            writer: Mutex::new(Writer { family: "asum".into(), by: None }),
            records,
            documents,
            sightings_kept: sightings::kept(),
            in_txn: false,
            rt: Some(rt),
        })
    }

    /// An empty store in memory: what a read of a store that does not
    /// exist yet sees, without creating the file.
    pub fn in_memory() -> AssetResult<Self> {
        Self::new(Arc::new(fndn_kv_stor_prs::mock::MockKvStore::new()))
    }

    /// Open (or create) an embedded redb store at `path`. One process at a
    /// time holds the file (a listing, a discovery, a dashboard of the
    /// console): its moment is waited out, up to [`fndn_kv_embedded::HELD_AT_MOST`].
    pub fn open(path: impl AsRef<Path>) -> AssetResult<Self> {
        Self::open_within(path, fndn_kv_embedded::HELD_AT_MOST)
    }

    /// The store file itself, or the register the nodes hold together:
    /// where a feeder keeps tables of its own beside the register's
    /// ([`Self::new`] puts the register over it). Waits like [`Self::open`].
    pub async fn open_kv(path: impl AsRef<Path>) -> AssetResult<Arc<dyn KvStore>> {
        if fndn_prim::shared::holds(path.as_ref()).map_err(backend)? {
            return Ok(shared::SharedKv::open(path.as_ref()).map_err(backend)?);
        }
        Ok(fndn_kv_embedded::EmbeddedKv::open_in_turn(path.as_ref(), &["default"], true, fndn_kv_embedded::HELD_AT_MOST).await.map_err(backend)?)
    }

    /// [`Self::open`] that waits `at_most` for another holder of the file.
    pub fn open_within(path: impl AsRef<Path>, at_most: std::time::Duration) -> AssetResult<Self> {
        // the register the nodes hold together, where the estate has one
        if fndn_prim::shared::holds(path.as_ref()).map_err(backend)? {
            return Self::new(shared::SharedKv::open(path.as_ref()).map_err(backend)?);
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(backend)?;
        let turn = fndn_kv_embedded::EmbeddedKv::open_in_turn(path.as_ref(), &["default"], true, at_most);
        let kv = if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| rt.block_on(turn))
        } else {
            rt.block_on(turn)
        }
        .map_err(backend)?;
        // Rebuild with the shared runtime (new() creates its own).
        dispose_runtime(rt);
        Self::new(kv)
    }

    /// The family the events of the following writes name (`disc`,
    /// `aspm`, `asim`, …). Default `asum`.
    pub fn set_family(&self, family: impl Into<String>) {
        self.writer.lock().family = family.into();
    }

    /// The account the events of the following writes name (`by` in the
    /// event data). Default none.
    pub fn set_actor(&self, by: impl Into<String>) {
        let by = by.into();
        self.writer.lock().by = if by.is_empty() { None } else { Some(by) };
    }

    /// Run `f` over a staging view of this store and apply everything it
    /// wrote in ONE backend write transaction — all of it lands, or none
    /// of it does. `commit = false` drops the staged writes: a dry run
    /// that computed exactly what a real run would do.
    pub(crate) fn staged<T>(
        &self,
        commit: bool,
        f: impl FnOnce(&AsumStore) -> AsumResult<T>,
    ) -> AsumResult<T> {
        if self.in_txn {
            // already a staging view: the outer call commits or drops
            return f(self);
        }
        let overlay = Arc::new(staged::StagedKv::new(self.kv.clone()));
        let out = {
            let mut view = AsumStore::new(overlay.clone())?;
            view.in_txn = true;
            view.sightings_kept = self.sightings_kept;
            *view.writer.lock() = self.writer.lock().clone();
            f(&view)?
        };
        if commit {
            self.wait(overlay.commit()).map_err(backend)?;
        }
        Ok(out)
    }

    /// Run `f` as ONE write transaction: everything it writes through the
    /// store handed to it lands together, or nothing does. The facet,
    /// class, record and event calls may be used inside it. A feeder
    /// (aspm, asim) writes a whole change of its own this way.
    pub fn atomically<T>(&self, f: impl FnOnce(&AsumStore) -> AsumResult<T>) -> AsumResult<T> {
        self.staged(true, f)
    }

    /// [`AsumStore::atomically`] ONCE for a step of a workflow run: the mark of
    /// `work` lands in the same transaction as what `f` writes, so a repeated
    /// start finds it and writes nothing; the answer is the first start's.
    /// Without `work` (a person's call) it is `atomically`.
    pub fn once<T: serde::Serialize + serde::de::DeserializeOwned>(&self, work: Option<&fndn_prim::once::Work>, f: impl FnOnce(&AsumStore) -> AsumResult<T>) -> AsumResult<(T, bool)> {
        use fndn_prim::once::Once;
        let Some(w) = work else { return self.atomically(f).map(|t| (t, false)) };
        let done = w.in_database(
            |id| self.document::<String>(ONCE, id).map_err(AsumError::from),
            |id| {
                self.atomically(|s| {
                    if s.document::<String>(ONCE, id)?.is_some_and(|m| w.result(&m).is_some()) {
                        return Err(AsumError::Refused("an earlier start of this step has done it".into()));
                    }
                    let t = f(s)?;
                    let text = serde_json::to_string(&t).map_err(|e| AsumError::from(backend(e)))?;
                    s.put_document(ONCE, id, &w.mark(&text))?;
                    for old in s.documents_of::<String>(ONCE)?.iter().filter_map(|m| fndn_prim::once::old(m)) {
                        s.delete_document(ONCE, &old)?;
                    }
                    Ok(t)
                })
            },
        )?;
        match done {
            Once::Done(t) => Ok((t, false)),
            Once::Already(text) => Ok((serde_json::from_str(&text).map_err(|e| AsumError::from(backend(e)))?, true)),
        }
    }

    /// Ingest one call's assets and relationships ALL-OR-NOTHING: every
    /// write (the raw records, the CI record, the register adoption, the
    /// graph edges, the events) is staged over the backend and applied in
    /// ONE write transaction at the end — a relationship that fails (say,
    /// a missing endpoint) leaves the store exactly as it was. Assets are
    /// applied before relationships, so a call may relate the assets it
    /// brings. Returns (assets, relationships) ingested.
    pub fn ingest(
        &self,
        assets: Vec<Asset>,
        rels: Vec<Relationship>,
    ) -> AssetResult<(usize, usize)> {
        let (na, nr) = (assets.len(), rels.len());
        let r = self.staged(true, |view| {
            for a in assets {
                view.put_asset(a)?;
            }
            for r in rels {
                view.put_relationship(r)?;
            }
            Ok(())
        });
        match r {
            Ok(()) => Ok((na, nr)),
            Err(AsumError::Asset(e)) => Err(e),
            Err(e) => Err(backend(e)),
        }
    }

    /// The asset a register code names (`aspm:PMP-01`).
    ///
    /// The namespace of a register code is its family's name: a code that
    /// was written while the family had another name
    /// ([`renamed_families`]) is found under the name of today.
    pub fn by_code(&self, namespace: &str, code: &str) -> AssetResult<Option<Asset>> {
        let namespace = renamed_families::current(namespace);
        for ns in renamed_families::names(namespace) {
            if let Some(a) = self.asset_by_identity(&IdentityKey::Code { namespace: ns.into(), code: code.into() })? {
                return Ok(Some(a));
            }
        }
        Ok(None)
    }

    /// The asset a manufacturer's serial names. Two assets that carry the
    /// same serial before [`AsumStore::merge_by_serial`] has united them:
    /// the index answers with the one written last.
    pub fn by_serial(&self, manufacturer: &str, serial: &str) -> AssetResult<Option<Asset>> {
        self.asset_by_identity(&IdentityKey::Serial {
            manufacturer: manufacturer.into(),
            serial: serial.into(),
        })
    }

    /// The assets whose id starts with the hex `prefix` (case ignored).
    pub fn by_id_prefix(&self, prefix: &str) -> AssetResult<Vec<Asset>> {
        let p = prefix.trim().to_ascii_lowercase();
        Ok(self.all_assets()?.into_iter().filter(|a| a.id.to_hex().starts_with(&p)).collect())
    }

    fn rel_key(from: &AssetId, to: &AssetId, kind: RelationshipKind) -> Vec<u8> {
        let label = kind_label(kind);
        let mut k = Vec::with_capacity(64 + label.len());
        k.extend_from_slice(&from.0);
        k.extend_from_slice(&to.0);
        k.extend_from_slice(label.as_bytes());
        k
    }

    pub(crate) fn read_asset(&self, id: &AssetId) -> AssetResult<Option<Asset>> {
        match self.wait(self.kv.get(&self.assets, &id.0)).map_err(backend)? {
            Some(b) => Ok(Some(serde_json::from_slice(&b).map_err(backend)?)),
            None => Ok(None),
        }
    }

    pub(crate) fn write_asset(&self, asset: &Asset) -> AssetResult<()> {
        let bytes = serde_json::to_vec(asset).map_err(backend)?;
        self.wait(self.kv.put(&self.assets, &asset.id.0, &bytes)).map_err(backend)?;
        // identity index: primary + aliases
        self.wait(self.kv.put(&self.identity, asset.primary_identity.canonical().as_bytes(), &asset.id.0))
            .map_err(backend)?;
        for alias in &asset.aliases {
            self.wait(self.kv.put(&self.identity, alias.canonical().as_bytes(), &asset.id.0))
                .map_err(backend)?;
        }
        // record: CMDB CI — the class follows discovery; the STATUS is the
        // service side's (degraded/down/retired set elsewhere) and an
        // `Asset` carries none, so a re-ingest keeps the recorded one and
        // only a new CI starts `Operational`.
        let mut ci = Ci::from_asset(asset);
        if let Some(existing) = self.wait(self.cmdb.get_ci(&asset.id)).map_err(backend)? {
            ci.status = existing.status;
        }
        self.wait(self.cmdb.upsert_ci(&ci)).map_err(backend)?;
        // record: register adoption — ONLY if absent (the lifecycle is
        // the register's)
        if self.wait(self.register.get(&asset.id)).map_err(backend)?.is_none() {
            self.wait(self.register.put(&ManagedAsset::for_asset(asset)))
                .map_err(backend)?;
        }
        Ok(())
    }

    /// The asset that answers for `id` today: `id` itself while the register
    /// holds it, else the asset it was merged into (and so on, when that one
    /// was merged too). An id nobody answers for is given back as it is.
    pub fn resolve(&self, id: &AssetId) -> AssetResult<AssetId> {
        let mut at = *id;
        let mut seen = BTreeSet::new();
        while self.read_asset(&at)?.is_none() {
            // a circle in the log leads nowhere
            if !seen.insert(at) {
                return Ok(*id);
            }
            let last = self.events(&at)?.pop();
            let into = last.filter(|e| e.what == "merged-into").and_then(|e| e.data.get("into").and_then(|v| v.as_str()).and_then(events::parse_hex_id));
            match into {
                Some(n) => at = n,
                None => return Ok(*id),
            }
        }
        Ok(at)
    }

    /// A SIGHTING OF AN ASSET THE REGISTER KEEPS UNDER ANOTHER ID — one that
    /// was merged, or whose primary key was exchanged — is a sighting of
    /// that asset: it takes its id and its primary key, and the key it came
    /// with stays an alias. Without this the next discovery would bring a
    /// merged asset back as a second one.
    pub(crate) fn redirect(&self, asset: &mut Asset) -> AssetResult<()> {
        if self.read_asset(&asset.id)?.is_some() {
            return Ok(());
        }
        let mut home = self.resolve(&asset.id)?;
        if home == asset.id {
            // the primary key of another record: the record was re-keyed
            match self.asset_by_identity(&asset.primary_identity)? {
                Some(x) if x.primary_identity == asset.primary_identity => home = x.id,
                _ => return Ok(()),
            }
        }
        let Some(x) = self.read_asset(&home)? else { return Ok(()) };
        asset.id = home;
        let came_with = std::mem::replace(&mut asset.primary_identity, x.primary_identity.clone());
        asset.aliases.retain(|k| *k != x.primary_identity);
        if came_with != x.primary_identity {
            asset.add_alias(came_with);
            // the record has its name and its class: those of the one it
            // took in are a merge's conflict, not news
            if !byhand::says(asset) {
                asset.name.clear();
                if !x.class.is_empty() {
                    asset.class.clear();
                }
            }
        }
        Ok(())
    }

    fn read_rel(&self, key: &[u8]) -> AssetResult<Option<Relationship>> {
        match self.wait(self.kv.get(&self.rels, key)).map_err(backend)? {
            Some(b) => Ok(Some(serde_json::from_slice(&b).map_err(backend)?)),
            None => Ok(None),
        }
    }

    fn all_rels(&self) -> AssetResult<Vec<Relationship>> {
        let rows = self.wait(self.kv.scan(&self.rels, ScanRange::all())).map_err(backend)?;
        rows.iter().map(|(_, v)| serde_json::from_slice(v).map_err(backend)).collect()
    }

    /// Take an asset out, with everything the register keeps ABOUT it: its
    /// keys (only those that still lead to it), its relationships, its CI,
    /// its register record and the records of every discipline. Nothing is
    /// left that names an asset which is not there.
    fn delete_asset_in(&self, id: &AssetId) -> AssetResult<bool> {
        let Some(asset) = self.read_asset(id)? else { return Ok(false) };
        for k in std::iter::once(&asset.primary_identity).chain(asset.aliases.iter()) {
            let k = k.canonical();
            // a key another asset holds by now is that asset's
            if self.wait(self.kv.get(&self.identity, k.as_bytes())).map_err(backend)?.is_some_and(|b| b.as_ref() == id.0.as_slice()) {
                self.wait(self.kv.delete(&self.identity, k.as_bytes())).map_err(backend)?;
            }
        }
        // relationship records touching this asset (+ graph edges via remove_ci)
        for rel in self.all_rels()? {
            if rel.from == *id || rel.to == *id {
                self.wait(self.kv.delete(&self.rels, &Self::rel_key(&rel.from, &rel.to, rel.kind))).map_err(backend)?;
            }
        }
        self.wait(self.cmdb.remove_ci(id)).map_err(backend)?;
        self.wait(self.register.remove(id)).map_err(backend)?;
        for (discipline, k, _) in self.records_on(id)? {
            self.delete_record(id, &discipline, &k)?;
        }
        self.forget_by_hand(id)?;
        self.wait(self.kv.delete(&self.assets, &id.0)).map_err(backend)?;
        // the asset is RETIRED, not erased: its history stays, and the
        // state before the retirement is the event before it (`list --at`)
        self.append_event(id, "retired", serde_json::json!({ "name": asset.name, "key": asset.primary_identity.label() }))?;
        Ok(true)
    }

    /// Point an identity key at `id` in the index.
    pub(crate) fn index_identity(&self, key: &IdentityKey, id: &AssetId) -> AssetResult<()> {
        self.wait(self.kv.put(&self.identity, key.canonical().as_bytes(), &id.0)).map_err(backend)
    }

    /// Unite `secondary` into `primary`: identities, sightings, tags, the
    /// class where the primary has none, and the facets (the primary's
    /// values win; every field where both hold a different value is
    /// returned as a conflict). Relationships are re-pointed, the
    /// secondary's identities resolve to the primary, and the secondary's
    /// raw record, CI record and register record go. Its events stay: the
    /// log is never edited, and a `merged` event on the primary names it.
    pub fn merge_into(&self, primary: &AssetId, secondary: &AssetId) -> AssetResult<(Asset, Vec<String>)> {
        let mut prim = self
            .read_asset(primary)?
            .ok_or_else(|| AssetError::NotFound(primary.to_hex()))?;
        let sec = self
            .read_asset(secondary)?
            .ok_or_else(|| AssetError::NotFound(secondary.to_hex()))?;
        // absorb identities, sightings, tags
        prim.add_alias(sec.primary_identity.clone());
        for alias in sec.aliases.clone() {
            prim.add_alias(alias);
        }
        for record in sec.provenance.clone() {
            prim.add_sighting(record);
        }
        sightings::limit(&mut prim.provenance, self.sightings_kept);
        for tag in &sec.tags {
            prim.tags.insert(tag.clone());
        }
        // the class and the facets
        if prim.class.is_empty() && !sec.class.is_empty() {
            prim.class = sec.class.clone();
        }
        let mut conflicts = Vec::new();
        if prim.class != sec.class && !sec.class.is_empty() {
            conflicts.push(format!("class: {} kept, {} dropped", prim.class, sec.class));
        }
        let (facets, mut cs) = facets::merge_facets(&sec.facets, &prim.facets)?;
        prim.facets = facets;
        conflicts.append(&mut cs);
        // re-point relationships touching the secondary
        for rel in self.all_rels()? {
            if rel.from == *secondary || rel.to == *secondary {
                self.delete_relationship(&rel.from, &rel.to, rel.kind)?;
                let mut moved = rel.clone();
                if moved.from == *secondary {
                    moved.from = *primary;
                }
                if moved.to == *secondary {
                    moved.to = *primary;
                }
                if moved.from != moved.to {
                    self.put_relationship(moved)?;
                }
            }
        }
        // secondary's identities now resolve to the primary
        self.index_identity(&sec.primary_identity, primary)?;
        for alias in &sec.aliases {
            self.index_identity(alias, primary)?;
        }
        // the secondary's per-discipline records move to the primary; what
        // moved is named in the event, so a split can give it back
        let mut records = Vec::new();
        for (d, k, v) in self.records_on(secondary)? {
            let both = self.record(primary, &d, &k)?.is_some();
            records.push(serde_json::json!({ "discipline": d, "key": k, "value": v, "both": both }));
        }
        conflicts.extend(self.move_records(secondary, primary)?);
        // the register record: a side somebody manages is kept over one
        // discovery only found (`Planned`, no owner)
        let (mp, ms) = (
            self.wait(self.register.get(primary)).map_err(backend)?,
            self.wait(self.register.get(secondary)).map_err(backend)?,
        );
        let ms_kept = serde_json::to_value(&ms).map_err(backend)?;
        let unmanaged = |m: &ManagedAsset| m.lifecycle == asfm_asset::Lifecycle::Planned && m.owner.is_none();
        if let Some(mut m) = ms.clone().filter(|m| !unmanaged(m)) {
            if mp.as_ref().is_none_or(unmanaged) {
                m.asset_id = *primary;
                m.name = prim.name.clone();
                self.wait(self.register.put(&m)).map_err(backend)?;
            }
        }
        if let (Some(p), Some(x)) = (mp.as_ref().filter(|m| !unmanaged(m)), ms.as_ref().filter(|m| !unmanaged(m))) {
            // two managed records: the primary's word stays, and what the
            // other one said is named — an owner only it had is taken over
            match (&p.owner, &x.owner) {
                (None, Some(o)) => {
                    let mut m = p.clone();
                    m.owner = Some(o.clone());
                    self.wait(self.register.put(&m)).map_err(backend)?;
                }
                (Some(a), Some(b)) if a != b => conflicts.push(format!("owner: {a} kept, {b} dropped")),
                _ => {}
            }
            if p.lifecycle != x.lifecycle {
                conflicts.push(format!("state: {} kept, {} dropped", p.lifecycle, x.lifecycle));
            }
        }
        self.merge_by_hand(primary, secondary, prim.class == sec.class)?;
        self.wait(self.register.move_disposal(secondary, primary)).map_err(backend)?;
        // remove the secondary entity (raw record and both records)
        self.wait(self.cmdb.remove_ci(secondary)).map_err(backend)?;
        self.wait(self.register.remove(secondary)).map_err(backend)?;
        self.wait(self.kv.delete(&self.assets, &secondary.0)).map_err(backend)?;
        // persist the merged primary (re-index + refresh the records)
        self.write_asset(&prim)?;
        self.append_event(
            secondary,
            "merged-into",
            serde_json::json!({
                "into": primary.to_hex(),
                "register": ms_kept,
                "records": records,
            }),
        )?;
        self.append_event(
            primary,
            "merged",
            serde_json::json!({
                "absorbed": secondary.to_hex(),
                "key": sec.primary_identity.label(),
                "conflicts": conflicts,
            }),
        )?;
        Ok((prim, conflicts))
    }
}

/// `key=` — a tag that names a key and no value: the sighting says the
/// asset has none of it (a device in no zone, a port nobody is logged in on).
fn says_none(tag: &str) -> bool {
    tag.split_once('=').is_some_and(|(_, v)| v.is_empty())
}

/// WHAT A SIGHTING MAY CHANGE IN A RECORD'S TAGS. The record's tags are
/// every source's and the people's; a sighting speaks for the keys it names
/// and for no other:
///
/// - `key=value` REPLACES the record's values of that key (a sighting that
///   brings several values of one key brings them all);
/// - `key=` (no value) REMOVES the key;
/// - a plain tag (no `=`) is ADDED, and none is ever removed;
/// - a tag whose key the sighting does not name STAYS.
///
/// Returns what was added and what was removed, sorted.
pub(crate) fn refresh_tags(record: &mut std::collections::HashSet<String>, sighting: &std::collections::HashSet<String>) -> (Vec<String>, Vec<String>) {
    let named: std::collections::BTreeSet<&str> = sighting.iter().filter_map(|t| t.split_once('=').map(|(k, _)| k)).collect();
    let mut next: std::collections::HashSet<String> = record
        .iter()
        .filter(|t| t.split_once('=').is_none_or(|(k, _)| !named.contains(k)))
        .cloned()
        .collect();
    next.extend(sighting.iter().filter(|t| !says_none(t)).cloned());
    let mut added: Vec<String> = next.difference(record).cloned().collect();
    let mut removed: Vec<String> = record.difference(&next).cloned().collect();
    added.sort();
    removed.sort();
    *record = next;
    (added, removed)
}

/// WHAT A SIGHTING MAY CHANGE IN A RECORD'S META. The meta is typed by the
/// asset's category; a sighting of the same type OVERWRITES the fields it
/// says (a value that is neither null nor an empty text, list or map) and
/// leaves every field it does not say as the record has it — a bag
/// (`other`) key by key. A sighting of another type changes nothing: what
/// an asset is does not follow a later sighting. Returns the new meta and,
/// per changed field, `{from, to}` — `None` where nothing changes.
pub(crate) fn refresh_meta(record: &ifas_entity::AssetMeta, sighting: &ifas_entity::AssetMeta) -> Option<(ifas_entity::AssetMeta, serde_json::Map<String, serde_json::Value>)> {
    use serde_json::Value;
    let (Value::Object(mut have), Value::Object(said)) = (serde_json::to_value(record).ok()?, serde_json::to_value(sighting).ok()?) else { return None };
    if have.get("type") != said.get("type") {
        return None;
    }
    let mut fields = serde_json::Map::new();
    for (k, v) in said {
        let unsaid = match &v {
            Value::Null => true,
            Value::String(s) => s.is_empty(),
            Value::Array(a) => a.is_empty(),
            Value::Object(o) => o.is_empty(),
            _ => false,
        };
        if unsaid || have.get(&k) == Some(&v) {
            continue;
        }
        let from = have.insert(k.clone(), v.clone()).unwrap_or(Value::Null);
        fields.insert(k, serde_json::json!({ "from": from, "to": v }));
    }
    if fields.is_empty() {
        return None;
    }
    // (a meta the merged fields do not make is not taken)
    Some((serde_json::from_value(Value::Object(have)).ok()?, fields))
}

impl AsumStore {
    /// The upsert under [`AssetStore::put_asset`], after the guard.
    pub(crate) fn upsert(&self, asset: Asset) -> AssetResult<()> {
        asset.primary_identity.validate()?;
        for alias in &asset.aliases {
            alias.validate()?;
        }
        // Idempotent upsert: merge sightings/aliases into the existing
        // record; the facets of the newer sighting win; a sighting that is not older than what the record knows
        // REFRESHES its name, its class, its tags and its meta
        // ([`refresh_tags`], [`refresh_meta`]) — the name and the class only
        // while no person has given them ([`byhand`]).
        let person = byhand::says(&asset);
        let (named, classed) = (!asset.name.is_empty(), !asset.class.is_empty());
        let mut rekeyed = None;
        let mut refreshed = serde_json::Map::new();
        let (merged, created) = match self.read_asset(&asset.id)? {
            Some(mut existing) => {
                // RE-KEY: a sighting that names the record's primary
                // identity as its ALIAS and brings another primary (a
                // device its driver now keys on the serial, the management
                // endpoint it was known by an alias) moves the record to
                // that key. The record stays where it is — its id, its
                // events, its relationships, its CI and register records —
                // and the key it had becomes an alias. A key that names
                // another asset moves nothing: uniting two records is
                // [`AsumStore::merge_into`]'s.
                if asset.primary_identity != existing.primary_identity
                    && asset.aliases.contains(&existing.primary_identity)
                    && self.asset_by_identity(&asset.primary_identity)?.is_none_or(|a| a.id == existing.id)
                {
                    let from = std::mem::replace(&mut existing.primary_identity, asset.primary_identity.clone());
                    let key = existing.primary_identity.clone();
                    existing.aliases.retain(|k| *k != key);
                    existing.add_alias(from.clone());
                    rekeyed = Some(from);
                }
                // REFRESH: what the sighting says of the asset NOW. A
                // sighting older than the record's last one (a migration
                // copying a register's history, a late import) is
                // provenance only and overwrites nothing.
                let current = asset.provenance.iter().map(|p| p.observed_at).max().is_none_or(|t| t >= existing.last_seen);
                if current || rekeyed.is_some() {
                    let (added, removed) = refresh_tags(&mut existing.tags, &asset.tags);
                    if !added.is_empty() || !removed.is_empty() {
                        refreshed.insert("tags".into(), serde_json::json!({ "added": added, "removed": removed }));
                    }
                    if let Some((meta, fields)) = refresh_meta(&existing.meta, &asset.meta) {
                        existing.meta = meta;
                        refreshed.insert("meta".into(), serde_json::Value::Object(fields));
                    }
                }
                for record in asset.provenance {
                    existing.add_sighting(record);
                }
                sightings::limit(&mut existing.provenance, self.sightings_kept);
                for alias in asset.aliases {
                    existing.add_alias(alias);
                }
                let held = self.by_hand(&existing)?;
                let may = |held: bool| person || (current && !held);
                if !asset.name.is_empty() && asset.name != existing.name && may(held.name) {
                    refreshed.insert("name".into(), serde_json::json!({ "from": existing.name, "to": asset.name }));
                    existing.name = asset.name;
                }
                // (an asset without a class takes the first one said)
                if !asset.class.is_empty() && asset.class != existing.class && (existing.class.is_empty() || may(held.class)) {
                    refreshed.insert("class".into(), serde_json::json!({ "from": existing.class, "to": asset.class }));
                    existing.class = asset.class;
                }
                if !asset.facets.is_empty() {
                    let before = existing.facets.clone();
                    existing.facets = facets::merge_facets(&existing.facets, &asset.facets)?.0;
                    // a facet merge by a sighting is a change: named per facet
                    let changed = facets::changed_facets(&before, &existing.facets);
                    if !changed.is_empty() {
                        refreshed.insert("facets".into(), serde_json::json!(changed));
                    }
                }
                (existing, false)
            }
            None => {
                // (`key=` — "none of this" — is said to a record that
                // holds the key; a new record has nothing to drop)
                let mut asset = asset;
                asset.tags.retain(|t| !says_none(t));
                (asset, true)
            }
        };
        self.write_asset(&merged)?;
        if person {
            self.note_by_hand(&merged.id, named, classed)?;
        }
        // the log keeps the creation; a later sighting is the asset's
        // provenance, and an event only where it changes the record
        if created {
            self.append_event(
                &merged.id,
                "created",
                serde_json::json!({ "key": merged.primary_identity.label(), "name": merged.name }),
            )?;
        }
        if let Some(from) = rekeyed {
            self.append_event(
                &merged.id,
                "rekeyed",
                serde_json::json!({ "from": from.label(), "key": merged.primary_identity.label() }),
            )?;
        }
        // what a later sighting changed: one event naming every change
        // (a sighting that says what the record says already is none)
        if !refreshed.is_empty() {
            self.append_event(&merged.id, "refreshed", serde_json::Value::Object(refreshed))?;
        }
        Ok(())
    }
}

impl AssetStore for AsumStore {
    /// Every feeder's write passes THE GUARD ([`guard`]): a body field
    /// another family wrote is never overwritten by a contradicting value —
    /// the value is queued for review instead.
    fn put_asset(&self, asset: Asset) -> AssetResult<()> {
        self.put_asset_fed(asset, &guard::Feed::default()).map(|_| ())
    }

    fn get_asset(&self, id: &AssetId) -> AssetResult<Option<Asset>> {
        self.read_asset(id)
    }

    fn delete_asset(&self, id: &AssetId) -> AssetResult<bool> {
        match self.staged(true, |s| Ok(s.delete_asset_in(id)?)) {
            Ok(gone) => Ok(gone),
            Err(AsumError::Asset(e)) => Err(e),
            Err(e) => Err(backend(e)),
        }
    }

    fn asset_by_identity(&self, key: &IdentityKey) -> AssetResult<Option<Asset>> {
        match self
            .wait(self.kv.get(&self.identity, key.canonical().as_bytes()))
            .map_err(backend)?
        {
            Some(b) => {
                let arr: [u8; 32] =
                    b.as_ref().try_into().map_err(|_| backend("corrupt identity index"))?;
                self.read_asset(&AssetId(arr))
            }
            None => Ok(None),
        }
    }

    fn put_relationship(&self, mut rel: Relationship) -> AssetResult<()> {
        // an end that was merged is the asset it was merged into
        let as_sighted = rel.from == rel.to;
        (rel.from, rel.to) = (self.resolve(&rel.from)?, self.resolve(&rel.to)?);
        if rel.from == rel.to && !as_sighted {
            // two records of one asset, related to each other: no relation
            return Ok(());
        }
        if self.read_asset(&rel.from)?.is_none() {
            return Err(AssetError::InvalidRelationship {
                from: rel.from.to_hex(),
                to: rel.to.to_hex(),
                reason: "source asset not found".into(),
            });
        }
        if self.read_asset(&rel.to)?.is_none() {
            return Err(AssetError::InvalidRelationship {
                from: rel.from.to_hex(),
                to: rel.to.to_hex(),
                reason: "target asset not found".into(),
            });
        }
        let key = Self::rel_key(&rel.from, &rel.to, rel.kind);
        // Idempotent: merge sightings into an existing edge record.
        let (merged, new) = match self.read_rel(&key)? {
            Some(mut existing) => {
                for record in rel.provenance {
                    existing.add_sighting(record);
                }
                sightings::limit(&mut existing.provenance, self.sightings_kept);
                (existing, false)
            }
            None => (rel, true),
        };
        let bytes = serde_json::to_vec(&merged).map_err(backend)?;
        self.wait(self.kv.put(&self.rels, &key, &bytes)).map_err(backend)?;
        // CMDB adjacency (impact analysis)
        self.wait(self.cmdb.relate(merged.from, merged.kind, merged.to))
            .map_err(backend)?;
        // a new edge is an event on both of its assets (a further sighting
        // of the same edge is provenance only)
        if new {
            let kind = kind_label(merged.kind);
            self.append_event(&merged.from, "related", serde_json::json!({ "to": merged.to.to_hex(), "kind": kind }))?;
            self.append_event(&merged.to, "related", serde_json::json!({ "from": merged.from.to_hex(), "kind": kind }))?;
        }
        Ok(())
    }

    fn get_relationship(
        &self,
        from: &AssetId,
        to: &AssetId,
        kind: RelationshipKind,
    ) -> AssetResult<Option<Relationship>> {
        self.read_rel(&Self::rel_key(from, to, kind))
    }

    fn delete_relationship(
        &self,
        from: &AssetId,
        to: &AssetId,
        kind: RelationshipKind,
    ) -> AssetResult<bool> {
        let key = Self::rel_key(from, to, kind);
        if self.read_rel(&key)?.is_none() {
            return Ok(false);
        }
        self.wait(self.kv.delete(&self.rels, &key)).map_err(backend)?;
        self.wait(self.graph.remove_edge(&from.0, &kind_label(kind), &to.0))
            .map_err(backend)?;
        let label = kind_label(kind);
        self.append_event(from, "unrelated", serde_json::json!({ "to": to.to_hex(), "kind": label }))?;
        self.append_event(to, "unrelated", serde_json::json!({ "from": from.to_hex(), "kind": label }))?;
        Ok(true)
    }

    fn query(&self, q: &AssetQuery) -> AssetResult<Vec<Asset>> {
        let mut out = Vec::new();
        for asset in self.all_assets()? {
            if let Some(cat) = &q.category {
                if asset.kind.category() != cat {
                    continue;
                }
            }
            if let Some(kind) = &q.kind {
                if &asset.kind != kind {
                    continue;
                }
            }
            if !q.tags_all.iter().all(|t| asset.tags.contains(t)) {
                continue;
            }
            if !q.tags_any.is_empty() && !q.tags_any.iter().any(|t| asset.tags.contains(t)) {
                continue;
            }
            if let Some(needle) = &q.name_contains {
                if !asset.name.to_lowercase().contains(&needle.to_lowercase()) {
                    continue;
                }
            }
            if let Some(min) = q.min_confidence {
                let best = asset
                    .provenance
                    .iter()
                    .map(|p| p.confidence)
                    .fold(0.0f32, f32::max);
                if best < min {
                    continue;
                }
            }
            out.push(asset);
            if let Some(limit) = q.limit {
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    fn all_assets(&self) -> AssetResult<Vec<Asset>> {
        let rows = self.wait(self.kv.scan(&self.assets, ScanRange::all())).map_err(backend)?;
        rows.iter().map(|(_, v)| serde_json::from_slice(v).map_err(backend)).collect()
    }

    fn relationships_from(&self, from: &AssetId) -> AssetResult<Vec<Relationship>> {
        let rows = self
            .wait(self.kv.scan(&self.rels, ScanRange::prefix(from.0.to_vec())))
            .map_err(backend)?;
        rows.iter().map(|(_, v)| serde_json::from_slice(v).map_err(backend)).collect()
    }

    fn relationships_to(&self, to: &AssetId) -> AssetResult<Vec<Relationship>> {
        Ok(self.all_rels()?.into_iter().filter(|r| r.to == *to).collect())
    }

    fn traverse(&self, q: &TraversalQuery) -> AssetResult<Vec<Asset>> {
        let allowed = |k: RelationshipKind| {
            q.allowed_kinds.as_ref().map(|ks| ks.contains(&k)).unwrap_or(true)
        };
        let mut seen: BTreeSet<AssetId> = BTreeSet::new();
        seen.insert(q.root);
        let mut queue: VecDeque<(AssetId, usize)> = VecDeque::new();
        queue.push_back((q.root, 0));
        while let Some((node, depth)) = queue.pop_front() {
            if depth >= q.max_depth {
                continue;
            }
            let mut nexts: Vec<AssetId> = Vec::new();
            if matches!(q.direction, IoDirection::Outgoing | IoDirection::Both) {
                nexts.extend(
                    self.relationships_from(&node)?
                        .into_iter()
                        .filter(|r| allowed(r.kind))
                        .map(|r| r.to),
                );
            }
            if matches!(q.direction, IoDirection::Incoming | IoDirection::Both) {
                nexts.extend(
                    self.relationships_to(&node)?
                        .into_iter()
                        .filter(|r| allowed(r.kind))
                        .map(|r| r.from),
                );
            }
            for n in nexts {
                if seen.insert(n) {
                    queue.push_back((n, depth + 1));
                }
            }
        }
        let mut out = Vec::new();
        for id in seen {
            if let Some(a) = self.read_asset(&id)? {
                out.push(a);
            }
        }
        Ok(out)
    }

    fn merge_identities(&self, primary: &AssetId, secondary: &AssetId) -> AssetResult<Asset> {
        Ok(self.merge_into(primary, secondary)?.0)
    }

    fn stats(&self) -> AssetResult<StoreStats> {
        let assets = self.all_assets()?;
        let mut by_category: HashMap<String, usize> = HashMap::new();
        let mut alias_count = 0usize;
        for a in &assets {
            *by_category.entry(a.kind.category().to_string()).or_insert(0) += 1;
            alias_count += a.aliases.len();
        }
        Ok(StoreStats {
            asset_count: assets.len(),
            relationship_count: self.all_rels()?.len(),
            identity_alias_count: alias_count,
            by_category,
        })
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;
    use ifas_entity::{AssetKind, AssetMeta, ComputeKind, ComputeMeta, DiscoverySource, Fabric, ProvenanceRecord};

    pub fn sighting() -> ProvenanceRecord {
        ProvenanceRecord::new(DiscoverySource::Agent, Fabric::Unknown, 0.9, "test")
    }

    pub fn host(fqdn: &str, name: &str) -> Asset {
        Asset::new(
            IdentityKey::Fqdn { name: fqdn.into() },
            AssetKind::Compute(ComputeKind::PhysicalHost),
            name,
            AssetMeta::Compute(ComputeMeta::default()),
            sighting(),
        )
    }

    /// An asset with no kind of its own (the kind implies no facets).
    pub fn thing(code: &str) -> Asset {
        Asset::new(
            IdentityKey::Code { namespace: "test".into(), code: code.into() },
            AssetKind::Other { category: "asset".into(), kind: "asset".into() },
            code,
            AssetMeta::Other(Default::default()),
            sighting(),
        )
    }

    pub fn store() -> AsumStore {
        AsumStore::new(Arc::new(fndn_kv_stor_prs::mock::MockKvStore::new())).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;
    use asfm_asset::Lifecycle;

    #[test]
    fn ingest_writes_both_records_and_merges_idempotently() {
        let s = store();
        let a = host("web-01.example.com", "web-01");
        let id = a.id;
        s.put_asset(a.clone()).unwrap();
        // both records exist
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        assert!(rt.block_on(s.cmdb.get_ci(&id)).unwrap().is_some(), "CI record written");
        let managed = rt.block_on(s.register.get(&id)).unwrap().unwrap();
        assert_eq!(managed.lifecycle, Lifecycle::Planned);
        // advance the lifecycle, re-discover: lifecycle must SURVIVE
        rt.block_on(s.register.transition(&id, Lifecycle::Ordered)).unwrap();
        s.put_asset(host("web-01.example.com", "web-01")).unwrap();
        assert_eq!(
            rt.block_on(s.register.get(&id)).unwrap().unwrap().lifecycle,
            Lifecycle::Ordered,
            "re-discovery never resets the register lifecycle"
        );
        // provenance merged, not duplicated asset
        let merged = s.get_asset(&id).unwrap().unwrap();
        assert_eq!(merged.provenance.len(), 2, "second sighting merged");
        assert_eq!(s.stats().unwrap().asset_count, 1);
        // the log keeps the creation, not every sighting
        let ev = s.events(&id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["created"]);
    }

    #[test]
    fn relationships_feed_the_cmdb_impact_analysis() {
        let s = store();
        let h = host("host.example.com", "host");
        let d = host("db.example.com", "db");
        let (hid, did) = (h.id, d.id);
        s.put_asset(h).unwrap();
        s.put_asset(d).unwrap();
        s.put_relationship(Relationship::new(did, hid, RelationshipKind::HostedOn, sighting()))
            .unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let impacted = rt.block_on(s.cmdb.impacted_by(&hid)).unwrap();
        assert_eq!(impacted, [did].into_iter().collect(), "impact runs on the ingested graph");
        // endpoint rule
        let ghost = host("ghost.example.com", "ghost");
        assert!(matches!(
            s.put_relationship(Relationship::new(ghost.id, hid, RelationshipKind::HostedOn, sighting())),
            Err(AssetError::InvalidRelationship { .. })
        ));
    }

    #[test]
    fn identity_lookup_query_traverse() {
        let s = store();
        let h = host("host.example.com", "prod host");
        let d = host("db.example.com", "prod db");
        let (hid, did) = (h.id, d.id);
        s.put_asset(h).unwrap();
        s.put_asset(d).unwrap();
        s.put_relationship(Relationship::new(did, hid, RelationshipKind::HostedOn, sighting()))
            .unwrap();
        // by identity
        let found = s
            .asset_by_identity(&IdentityKey::Fqdn { name: "db.example.com".into() })
            .unwrap()
            .unwrap();
        assert_eq!(found.id, did);
        // query
        let q = AssetQuery { name_contains: Some("PROD".into()), ..Default::default() };
        assert_eq!(s.query(&q).unwrap().len(), 2);
        // traverse incoming from host (who depends on it)
        let t = TraversalQuery {
            root: hid,
            max_depth: 3,
            allowed_kinds: None,
            direction: IoDirection::Incoming,
        };
        let reached = s.traverse(&t).unwrap();
        assert_eq!(reached.len(), 2, "root + db");
    }

    #[test]
    fn delete_and_merge() {
        let s = store();
        let a = host("a.example.com", "a");
        let b = host("b.example.com", "b");
        let c = host("c.example.com", "c");
        let (aid, bid, cid) = (a.id, b.id, c.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        s.put_asset(c).unwrap();
        s.put_relationship(Relationship::new(cid, bid, RelationshipKind::DependsOn, sighting()))
            .unwrap();
        // merge b into a: c's edge re-points to a
        let merged = s.merge_identities(&aid, &bid).unwrap();
        assert!(merged.aliases.iter().any(|k| k.canonical().contains("b.example.com")));
        assert!(s.get_asset(&bid).unwrap().is_none(), "secondary gone");
        assert_eq!(s.relationships_to(&aid).unwrap().len(), 1, "edge re-pointed");
        // b's identity resolves to a now
        assert_eq!(
            s.asset_by_identity(&IdentityKey::Fqdn { name: "b.example.com".into() }).unwrap().unwrap().id,
            aid
        );
        // delete a: edges + records go with it
        assert!(s.delete_asset(&aid).unwrap());
        assert!(s.relationships_to(&aid).unwrap().is_empty());
        assert_eq!(s.stats().unwrap().asset_count, 1, "only c remains");
        assert!(!s.delete_asset(&aid).unwrap());
        // the history of both stays
        assert_eq!(s.events(&bid).unwrap().last().unwrap().what, "merged-into");
        assert_eq!(s.events(&aid).unwrap().last().unwrap().what, "retired");
    }

    #[test]
    fn ingest_is_all_or_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let s = AsumStore::open(dir.path().join("one.redb")).unwrap();
        let h = host("host.example.com", "host");
        let d = host("db.example.com", "db");
        let ghost = host("ghost.example.com", "ghost");
        let (hid, did) = (h.id, d.id);
        // the second relationship names an asset the call does not bring
        let err = s.ingest(
            vec![h.clone(), d.clone()],
            vec![
                Relationship::new(did, hid, RelationshipKind::HostedOn, sighting()),
                Relationship::new(ghost.id, hid, RelationshipKind::HostedOn, sighting()),
            ],
        );
        assert!(matches!(err, Err(AssetError::InvalidRelationship { .. })));
        let st = s.stats().unwrap();
        assert_eq!((st.asset_count, st.relationship_count), (0, 0), "nothing of the failed call landed");
        assert!(s.wait(s.cmdb.get_ci(&hid)).unwrap().is_none(), "no CI record either");
        assert!(s.events(&hid).unwrap().is_empty(), "no event either");
        // the same call without the bad edge lands whole — relationships
        // may relate the assets the same call brings
        let (na, nr) = s
            .ingest(vec![h, d], vec![Relationship::new(did, hid, RelationshipKind::HostedOn, sighting())])
            .unwrap();
        assert_eq!((na, nr), (2, 1));
        let st = s.stats().unwrap();
        assert_eq!((st.asset_count, st.relationship_count), (2, 1));
        assert_eq!(s.wait(s.cmdb.impacted_by(&hid)).unwrap().len(), 1, "graph edge committed");
        assert!(s.wait(s.register.get(&did)).unwrap().is_some(), "register adoption committed");
        // the creation event, and the new edge as an event on each of its assets
        let what = |id| s.events(id).unwrap().iter().map(|e| e.what.clone()).collect::<Vec<_>>();
        assert_eq!(what(&hid), ["created", "related"], "the creation and the relationship committed");
        assert_eq!(what(&did), ["created", "related"]);
    }

    #[test]
    fn reingest_keeps_the_ci_status() {
        let s = store();
        let a = host("web-01.example.com", "web-01");
        let id = a.id;
        s.put_asset(a).unwrap();
        let mut ci = s.wait(s.cmdb.get_ci(&id)).unwrap().unwrap();
        assert_eq!(ci.status, icsf_configuration::CiStatus::Operational, "a new CI starts Operational");
        ci.status = icsf_configuration::CiStatus::Degraded;
        s.wait(s.cmdb.upsert_ci(&ci)).unwrap();
        s.ingest(vec![host("web-01.example.com", "web-01")], vec![]).unwrap();
        assert_eq!(
            s.wait(s.cmdb.get_ci(&id)).unwrap().unwrap().status,
            icsf_configuration::CiStatus::Degraded,
            "re-discovery never resets the service-side status"
        );
    }

    #[test]
    fn persists_across_reopen_on_redb() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one.redb");
        let (hid, did);
        {
            let s = AsumStore::open(&path).unwrap();
            let h = host("host.example.com", "host");
            let d = host("db.example.com", "db");
            hid = h.id;
            did = d.id;
            s.put_asset(h).unwrap();
            s.put_asset(d).unwrap();
            s.put_relationship(Relationship::new(did, hid, RelationshipKind::HostedOn, sighting()))
                .unwrap();
        }
        let s = AsumStore::open(&path).unwrap();
        assert_eq!(s.stats().unwrap().asset_count, 2);
        assert_eq!(s.relationships_from(&did).unwrap().len(), 1);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        assert_eq!(rt.block_on(s.cmdb.impacted_by(&hid)).unwrap().len(), 1);
        assert_eq!(s.events(&hid).unwrap().iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["created", "related"], "the log persists");
    }

    /// One process at a time holds the file. The second one waits for it: a
    /// renewal keyed in while a listing reads is saved, not refused.
    #[test]
    fn a_register_held_for_a_moment_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one.redb");
        let held = AsumStore::open(&path).unwrap();
        let other = std::thread::spawn({
            let path = path.clone();
            move || {
                let s = AsumStore::open(&path).map_err(|e| e.to_string())?;
                s.put_asset(host("db.example.com", "db")).map_err(|e| e.to_string())
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(held);
        assert!(other.join().unwrap().is_ok(), "the second one had its turn");
        assert_eq!(AsumStore::open(&path).unwrap().stats().unwrap().asset_count, 1);
    }

    /// Held for good, or no register at all: said, not waited for without end.
    #[test]
    fn a_register_that_stays_held_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one.redb");
        let _held = AsumStore::open(&path).unwrap();
        let start = std::time::Instant::now();
        let e = AsumStore::open_within(&path, std::time::Duration::from_millis(200)).err().unwrap().to_string();
        assert!(e.contains("already open"), "{e}");
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        let start = std::time::Instant::now();
        assert!(AsumStore::open(dir.path()).is_err(), "a folder is no register");
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "another error is not waited for");
    }

    /// A switch as its driver wrote it before it read the serial (keyed on
    /// the management endpoint), and as it writes it since (keyed on the
    /// serial, the endpoint key an alias). The second carries the id of the
    /// record the store knows it by, as the write path's identification
    /// hands it over.
    fn switch(serial: Option<&str>) -> Asset {
        use ifas_entity::{AssetKind, AssetMeta, NetworkKind, NetworkMeta};
        let key = |v: &str| IdentityKey::Opaque { namespace: "net-cisco-switch".into(), value: v.into() };
        let endpoint = key("https://sw1.lab.example");
        let mut a = Asset::new(
            serial.map(key).unwrap_or_else(|| endpoint.clone()),
            AssetKind::Network(NetworkKind::Switch),
            "sw1",
            AssetMeta::Network(NetworkMeta::default()),
            sighting(),
        );
        a.tags.insert("net.mgmt_endpoint=https://sw1.lab.example".into());
        a.tags.insert(format!("net.ports_up={}", if serial.is_some() { 48 } else { 24 }));
        if let Some(s) = serial {
            a.tags.insert(format!("net.serial={s}"));
            a.aliases.push(endpoint.clone());
            a.id = AssetId::from_identity(&endpoint);
        }
        a
    }

    #[test]
    fn a_sighting_under_a_new_key_moves_the_record_and_keeps_its_history() {
        let key = |v: &str| IdentityKey::Opaque { namespace: "net-cisco-switch".into(), value: v.into() };
        let (endpoint, serial) = (key("https://sw1.lab.example"), key("FOC2301X0AB"));
        let s = store();
        // the store as it was: the switch under its endpoint, a lifecycle
        // of its own, a relationship, an event
        let old = switch(None);
        let id = old.id;
        let h = host("core.example.com", "core");
        let hid = h.id;
        s.ingest(vec![old, h], vec![]).unwrap();
        s.put_relationship(Relationship::new(hid, id, RelationshipKind::ConnectedTo, sighting())).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(s.register.transition(&id, Lifecycle::Ordered)).unwrap();
        s.append_event(&id, "inspected", serde_json::json!({})).unwrap();

        s.put_asset(switch(Some("FOC2301X0AB"))).unwrap();

        // ONE record, under the serial; the endpoint key is its alias
        assert_eq!(s.stats().unwrap().asset_count, 2);
        let a = s.get_asset(&id).unwrap().expect("the record stays where it is");
        assert_eq!(a.primary_identity, serial);
        assert_eq!(a.aliases, [endpoint.clone()], "the key it had is an alias, the new key is no alias of itself");
        assert_eq!(s.asset_by_identity(&serial).unwrap().unwrap().id, id);
        assert_eq!(s.asset_by_identity(&endpoint).unwrap().unwrap().id, id);
        // what the sighting says under the new key
        assert!(a.tags.contains("net.serial=FOC2301X0AB"));
        assert!(a.tags.contains("net.ports_up=48") && !a.tags.contains("net.ports_up=24"), "a key=value tag is replaced: {:?}", a.tags);
        assert_eq!(a.provenance.len(), 2);
        // its history: the events, the relationship, the lifecycle
        let ev = s.events(&id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["created", "related", "inspected", "rekeyed", "refreshed"]);
        assert_eq!(ev[3].data["from"], endpoint.label());
        assert_eq!(ev[3].data["key"], serial.label());
        assert_eq!(ev[4].data["tags"], serde_json::json!({ "added": ["net.ports_up=48", "net.serial=FOC2301X0AB"], "removed": ["net.ports_up=24"] }));
        assert_eq!(s.relationships_to(&id).unwrap().len(), 1);
        assert_eq!(rt.block_on(s.register.get(&id)).unwrap().unwrap().lifecycle, Lifecycle::Ordered);

        // read again: nothing moves a second time
        s.put_asset(switch(Some("FOC2301X0AB"))).unwrap();
        assert_eq!(s.events(&id).unwrap().len(), 5);
        // a sighting under the old key (the switch answered no serial once)
        // moves nothing back; what it says of the switch is taken
        s.put_asset(switch(None)).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert_eq!((a.primary_identity.clone(), a.aliases.clone()), (serial.clone(), vec![endpoint.clone()]));
        assert!(a.tags.contains("net.ports_up=24") && !a.tags.contains("net.ports_up=48"), "it says what it read: {:?}", a.tags);
        assert!(a.tags.contains("net.serial=FOC2301X0AB"), "a key the sighting does not name stays");
        let ev = s.events(&id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["created", "related", "inspected", "rekeyed", "refreshed", "refreshed"]);
        assert_eq!(ev[5].data["tags"], serde_json::json!({ "added": ["net.ports_up=24"], "removed": ["net.ports_up=48"] }));
    }

    /// An FC zone and a device as a SAN driver writes them: the zone names
    /// its members, the device its zones — or, in none, says so (`fc.zones=`).
    fn zone(members: &str, zoneset: Option<&str>) -> Asset {
        use ifas_entity::{AssetKind, AssetMeta};
        let mut bag = HashMap::new();
        bag.insert("zone".to_string(), "z_esx01_array1".to_string());
        bag.insert("member_count".to_string(), members.split(',').filter(|m| !m.is_empty()).count().to_string());
        if let Some(z) = zoneset {
            bag.insert("zoneset".to_string(), z.to_string());
        }
        let mut a = Asset::new(
            IdentityKey::Opaque { namespace: "fc-zone".into(), value: "10:00:c4:f5:7c:aa:bb:01#z_esx01_array1".into() },
            AssetKind::Other { category: "network".into(), kind: "fc-zone".into() },
            "z_esx01_array1",
            AssetMeta::Other(bag),
            sighting(),
        );
        a.tags.insert("fc.zone=z_esx01_array1".into());
        a.tags.insert(format!("fc.members={members}"));
        a
    }

    fn device(zones: &str, port: &str, speed: Option<u64>) -> Asset {
        use ifas_entity::{AssetKind, AssetMeta, NetworkKind, NetworkMeta};
        let mut a = Asset::new(
            IdentityKey::Wwn { wwn: "10:00:00:90:fa:00:00:01".into() },
            AssetKind::Network(NetworkKind::FcPort),
            "esx01-hba0",
            AssetMeta::Network(NetworkMeta { link_speed_mbps: speed, ..Default::default() }),
            sighting(),
        );
        a.tags.insert("fc.role=initiator".into());
        a.tags.insert(format!("fc.switch_port={port}"));
        a.tags.insert(format!("fc.zones={zones}"));
        a
    }

    #[test]
    fn a_later_sighting_refreshes_the_tags_and_the_meta_it_names() {
        let s = store();
        let first = device("z_esx01_array1,z_old", "0/1", Some(16_000));
        let id = first.id;
        s.put_asset(first).unwrap();
        // what the estate's people and another source said of it since
        let mut a = s.get_asset(&id).unwrap().unwrap();
        a.tags.insert("owner=team-vmw".into());
        a.tags.insert("critical".into());
        s.write_asset(&a).unwrap();
        // read again: another port, one zone less, the speed not answered
        s.put_asset(device("z_esx01_array1", "0/7", None)).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        let mut tags: Vec<&str> = a.tags.iter().map(String::as_str).collect();
        tags.sort();
        assert_eq!(tags, ["critical", "fc.role=initiator", "fc.switch_port=0/7", "fc.zones=z_esx01_array1", "owner=team-vmw"]);
        let ifas_entity::AssetMeta::Network(m) = &a.meta else { panic!("{:?}", a.meta) };
        assert_eq!(m.link_speed_mbps, Some(16_000), "a field the sighting does not say stays");
        let ev = s.events(&id).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["created", "refreshed"]);
        assert_eq!(
            ev[1].data,
            serde_json::json!({ "tags": {
                "added": ["fc.switch_port=0/7", "fc.zones=z_esx01_array1"],
                "removed": ["fc.switch_port=0/1", "fc.zones=z_esx01_array1,z_old"],
            } })
        );
        // the same again: provenance, no event
        s.put_asset(device("z_esx01_array1", "0/7", None)).unwrap();
        assert_eq!(s.events(&id).unwrap().len(), 2);
        assert_eq!(s.get_asset(&id).unwrap().unwrap().provenance.len(), 3);
        // in no zone any more, and a faster link: `fc.zones=` drops the key,
        // the said field is overwritten and the event names both
        s.put_asset(device("", "0/7", Some(32_000))).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert!(!a.tags.iter().any(|t| t.starts_with("fc.zones")), "{:?}", a.tags);
        assert!(a.tags.contains("owner=team-vmw") && a.tags.contains("critical"));
        let ifas_entity::AssetMeta::Network(m) = &a.meta else { panic!() };
        assert_eq!(m.link_speed_mbps, Some(32_000));
        let ev = s.events(&id).unwrap();
        assert_eq!(ev[2].what, "refreshed");
        assert_eq!(ev[2].data["tags"], serde_json::json!({ "added": [], "removed": ["fc.zones=z_esx01_array1"] }));
        assert_eq!(ev[2].data["meta"]["link_speed_mbps"], serde_json::json!({ "from": 16000, "to": 32000 }));
    }

    #[test]
    fn an_older_sighting_and_a_meta_of_another_type_overwrite_nothing() {
        use ifas_entity::{AssetMeta, ComputeMeta};
        let s = store();
        let first = device("z1", "0/1", Some(16_000));
        let id = first.id;
        s.put_asset(first).unwrap();
        // a sighting dated before the record's last one: provenance only
        let mut old = device("z0", "0/9", Some(8_000));
        for p in &mut old.provenance {
            p.observed_at -= chrono::Duration::days(30);
        }
        s.put_asset(old).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert!(a.tags.contains("fc.zones=z1") && a.tags.contains("fc.switch_port=0/1"), "{:?}", a.tags);
        assert_eq!(a.provenance.len(), 2);
        // a sighting that types it as something else: the meta stays
        let mut other = device("z1", "0/1", None);
        other.meta = AssetMeta::Compute(ComputeMeta::default());
        s.put_asset(other).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert!(matches!(&a.meta, AssetMeta::Network(m) if m.link_speed_mbps == Some(16_000)), "{:?}", a.meta);
        assert_eq!(s.events(&id).unwrap().iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["created"]);
    }

    #[test]
    fn a_new_record_holds_no_tag_that_says_none() {
        let s = store();
        let a = device("", "0/1", None);
        let id = a.id;
        s.put_asset(a).unwrap();
        assert!(!s.get_asset(&id).unwrap().unwrap().tags.iter().any(|t| t.starts_with("fc.zones")));
    }

    /// CONTRACT, an EXISTING store: a register file filled before (a zone
    /// with the members it had then, a lifecycle and an event of its own)
    /// is opened again and the SAN read into it once more.
    #[test]
    fn an_existing_store_takes_a_later_sightings_tags_and_meta() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("asum.redb");
        let (zid, did) = {
            let s = AsumStore::open(&path).unwrap();
            let (z, d) = (zone("10:00:00:90:fa:00:00:01,50:00:09:72:00:00:00:01", Some("cfg_prod")), device("z_esx01_array1", "0/1", Some(16_000)));
            let ids = (z.id, d.id);
            s.ingest(vec![z, d], vec![]).unwrap();
            s.put_relationship(Relationship::new(ids.0, ids.1, RelationshipKind::ConnectedTo, sighting())).unwrap();
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(s.register.transition(&ids.0, Lifecycle::Ordered)).unwrap();
            s.append_event(&ids.0, "inspected", serde_json::json!({})).unwrap();
            ids
        };
        {
            // the zoning changed: a member more, another zoneset; the HBA left the zone
            let s = AsumStore::open(&path).unwrap();
            let z = zone("10:00:00:90:fa:00:00:02,50:00:09:72:00:00:00:01,50:00:09:72:00:00:00:02", Some("cfg_2026"));
            s.ingest(vec![z, device("", "0/1", None)], vec![]).unwrap();
        }
        let s = AsumStore::open(&path).unwrap();
        assert_eq!(s.stats().unwrap().asset_count, 2);
        let z = s.get_asset(&zid).unwrap().unwrap();
        assert!(z.tags.contains("fc.members=10:00:00:90:fa:00:00:02,50:00:09:72:00:00:00:01,50:00:09:72:00:00:00:02"), "{:?}", z.tags);
        assert_eq!(z.tags.iter().filter(|t| t.starts_with("fc.members=")).count(), 1, "one value of the key");
        let ifas_entity::AssetMeta::Other(bag) = &z.meta else { panic!() };
        assert_eq!((bag["member_count"].as_str(), bag["zoneset"].as_str(), bag["zone"].as_str()), ("3", "cfg_2026", "z_esx01_array1"));
        let d = s.get_asset(&did).unwrap().unwrap();
        assert!(!d.tags.iter().any(|t| t.starts_with("fc.zones")), "the device is in no zone: {:?}", d.tags);
        assert!(matches!(&d.meta, ifas_entity::AssetMeta::Network(m) if m.link_speed_mbps == Some(16_000)));
        // its history stays: the events (and one more, naming the change),
        // the relationship, the lifecycle, the CI
        let ev = s.events(&zid).unwrap();
        assert_eq!(ev.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(), ["created", "related", "inspected", "refreshed"]);
        assert_eq!(ev[3].data["meta"]["zoneset"], serde_json::json!({ "from": "cfg_prod", "to": "cfg_2026" }));
        assert_eq!(ev[3].data["tags"]["removed"], serde_json::json!(["fc.members=10:00:00:90:fa:00:00:01,50:00:09:72:00:00:00:01"]));
        assert_eq!(s.relationships_from(&zid).unwrap().len(), 1);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        assert_eq!(rt.block_on(s.register.get(&zid)).unwrap().unwrap().lifecycle, Lifecycle::Ordered);
        assert!(rt.block_on(s.cmdb.get_ci(&zid)).unwrap().is_some());
    }

    #[test]
    fn a_key_that_names_another_asset_moves_nothing() {
        let key = |v: &str| IdentityKey::Opaque { namespace: "net-cisco-switch".into(), value: v.into() };
        let s = store();
        let old = switch(None);
        let id = old.id;
        s.put_asset(old).unwrap();
        // another record holds the serial already
        let mut other = thing("spare");
        other.aliases.push(key("FOC2301X0AB"));
        let other_id = other.id;
        s.put_asset(other).unwrap();
        s.put_asset(switch(Some("FOC2301X0AB"))).unwrap();
        let a = s.get_asset(&id).unwrap().unwrap();
        assert_eq!(a.primary_identity, key("https://sw1.lab.example"), "uniting two records is merge's");
        assert!(s.events(&id).unwrap().iter().all(|e| e.what != "rekeyed"));
        assert!(s.get_asset(&other_id).unwrap().is_some());
    }

    /// CONTRACT, an EXISTING store: a register file written before the
    /// driver keyed the switch on its serial is opened again and read into.
    #[test]
    fn an_existing_store_moves_its_record_to_the_new_key() {
        let key = |v: &str| IdentityKey::Opaque { namespace: "net-cisco-switch".into(), value: v.into() };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("asum.redb");
        let id = {
            let s = AsumStore::open(&path).unwrap();
            let old = switch(None);
            let id = old.id;
            s.ingest(vec![old], vec![]).unwrap();
            id
        };
        {
            let s = AsumStore::open(&path).unwrap();
            s.ingest(vec![switch(Some("FOC2301X0AB"))], vec![]).unwrap();
        }
        let s = AsumStore::open(&path).unwrap();
        assert_eq!(s.stats().unwrap().asset_count, 1);
        let a = s.asset_by_identity(&key("https://sw1.lab.example")).unwrap().expect("the old key still finds it");
        assert_eq!(a.id, id);
        assert_eq!(a.primary_identity, key("FOC2301X0AB"));
        assert_eq!(a.aliases, [key("https://sw1.lab.example")]);
        assert_eq!(s.events(&id).unwrap().iter().map(|e| e.what.clone()).collect::<Vec<_>>(), ["created", "rekeyed", "refreshed"]);
    }

    #[test]
    fn a_register_code_and_a_serial_find_the_asset() {
        let s = store();
        let a = host("ct.example.com", "ct")
            .with_class("ct-scanner");
        let mut a = a;
        a.add_alias(IdentityKey::Code { namespace: "aspm".into(), code: "CT-01".into() });
        a.add_alias(IdentityKey::Serial { manufacturer: "Siemens".into(), serial: "ct-4711".into() });
        let id = a.id;
        s.put_asset(a).unwrap();
        assert_eq!(s.by_code("aspm", "CT-01").unwrap().unwrap().id, id);
        assert!(s.by_code("aspm", "ct-01").unwrap().is_none(), "a code keeps its case");
        assert_eq!(s.by_serial("siemens", "CT4711").unwrap().unwrap().id, id, "serial ignores case and dashes");
        let hex = id.to_hex();
        assert_eq!(s.by_id_prefix(&hex[..8].to_uppercase()).unwrap().len(), 1);
    }

    #[test]
    fn the_default_store_is_under_the_data_root() {
        // one test owns the env vars (tests run in parallel threads)
        std::env::remove_var("AO_ASUM_STORAGE_REGISTER");
        std::env::remove_var("AO_HOME");
        std::env::set_var("AO_DATA", "/srv/aodata");
        assert_eq!(default_path(), PathBuf::from("/srv/aodata/asum/asum.redb"));
        std::env::set_var("AO_ASUM_STORAGE_REGISTER", "/x/u.redb");
        assert_eq!(default_path(), PathBuf::from("/x/u.redb"));
        // the settings file under AO_HOME, below the environment
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("config/asum")).unwrap();
        std::fs::write(home.path().join(SETTINGS_FILE), "# set by cfgs\nAO_ASUM_STORAGE_REGISTER=\"/srv/reg.redb\"\n").unwrap();
        std::env::set_var("AO_HOME", home.path());
        assert_eq!(default_path(), PathBuf::from("/x/u.redb"), "the environment wins");
        std::env::remove_var("AO_ASUM_STORAGE_REGISTER");
        assert_eq!(default_path(), PathBuf::from("/srv/reg.redb"), "else the settings file");
        std::env::remove_var("AO_HOME");
        std::env::remove_var("AO_DATA");
        // unset: fndn_prim::place's AO_DATA — under a test its scratch, never the live /dat/ao
        assert_eq!(default_path(), fndn_prim::place::Roots::now().data().join("asum/asum.redb"));
        assert!(!default_path().starts_with("/dat/ao"));
    }
}
