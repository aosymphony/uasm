//! # aoex-uasm — the universal asset management CLI
//!
//! uasm holds the one asset register of the estate (ISO 55000: an asset is
//! anything of value to the organization).
//! There is no physical/ICT split in it: what an asset is made of is its
//! facets (physical, compute, software, connectivity, data, autonomy), and
//! what it is called is its class.
//! pasm (the property activities) and iasm (the ICT activities) feed it.
//!
//! Every verb carries a card under `specs/run/wf/base/<verb>.yaml`; the
//! shared family router (`command_spec::router`) runs a card through the
//! workflow engine, and what is left here is the compiled implementation
//! of each verb.
//!
//! The store, the events, the facets, the merge and the migration live in
//! `uasm-lib-stor`; this file is the surface: clap flags in, catalogued
//! messages and one JSON (or text) report out.
//!
//! A changing verb (`ingest`, `facet set`, a real `merge`, a real
//! `migrate`) asks the account plane for its caller first (`accounts`),
//! and the events it writes name that account.

use std::path::PathBuf;

use clap::{CommandFactory, Parser, Subcommand};
use iasf_entity::store::AssetStore;
use iasf_entity::{builtin_classes, Asset, FacetEvidence, FacetKind, Relationship, RelationshipKind};
use serde_json::{json, Value};
use uasm_stor::{facets::gaps_of, UasmError, UasmStore};

mod accounts;

/// The verb → card surface, built from `specs/run/cli/cli.yaml` at COMPILE
/// time by the shared codegen (ao-clap `surface_gen`): the binary carries
/// the knowledge, never the yaml.
mod surface {
    include!(concat!(env!("OUT_DIR"), "/surface_gen.rs"));
}

/// Every verb the family router knows.
const UASM_VERBS: &[&str] = &["ingest", "show", "list", "facet", "classes", "merge", "migrate", "stats", "relate", "unrelate", "relations"];

fn router() -> command_spec::router::Family {
    command_spec::router::Family {
        name: "uasm",
        env_prefix: "UASM",
        share_dir: "ao-uasm",
        spec_path: "specs/run/cli/cli.yaml",
        routable_verbs: UASM_VERBS,
        workflow_verbs: surface::WORKFLOW_VERBS,
        mode_defaults: surface::MODE_DEFAULTS,
        compiled_verbs: surface::COMPILED_VERBS,
        restart_verbs: surface::RESTART_VERBS,
        idempotent_verbs: surface::IDEMPOTENT_VERBS,
        surface: surface::SURFACE,
        source_wf_dir: Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../specs/run/wf")),
        inline_flag: None,
    }
}

// ── MESSAGES ───────────────────────────────────────────────────────────
// Every outcome and every refusal a run shows goes through the fleet
// message handler: `UASM1001S 12:00:03 2 file(s) ingested …` on stderr and
// a JSONL record in the family's message file. The catalog rides in the
// binary.
const MSG_CATALOG: &str = include_str!("../../specs/msgs/messages.yaml");
static MSG: std::sync::Mutex<Option<msgh_lib::Handler>> = std::sync::Mutex::new(None);

/// The command a message names: the verb, with its subcommand under
/// `facet` (`facet set`).
fn command_words() -> String {
    std::env::args().skip(1).take_while(|a| !a.starts_with('-')).take(2).collect::<Vec<_>>().join(" ")
}

fn msg(number: u16, params: &[(&str, &str)]) {
    let mut g = MSG.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let h = msgh_lib::Handler::from_env("uasm")
            .unwrap_or_else(|_| msgh_lib::Handler::with_sinks("uasm", vec![Box::new(msgh_lib::StderrSink)]));
        let mut h = h.with_command(&command_words());
        if let Ok(cat) = msgh_lib::Catalog::from_yaml(MSG_CATALOG) {
            h = h.with_catalog(cat);
        }
        *g = Some(h);
    }
    if let Some(h) = g.as_mut() {
        if h.emitc(number, params).is_ok() {
            return;
        }
    }
    let text = params.iter().map(|(_, v)| v.to_string()).collect::<Vec<_>>().join(" ");
    eprintln!("[uasm] #{number} {text}");
}

/// Say no: one message, exit 1.
fn fail(number: u16, params: &[(&str, &str)]) -> ! {
    msg(number, params);
    std::process::exit(1)
}

/// The account plane said no — one message per rule.
fn refuse_account(e: &accounts::Refused) -> ! {
    let cmd = command_words();
    match e {
        accounts::Refused::NoSession => fail(9010, &[("command", &cmd)]),
        accounts::Refused::BadSession => fail(9011, &[]),
        accounts::Refused::NoRole { user, need } => fail(9012, &[("user", user), ("command", &cmd), ("need", need)]),
        accounts::Refused::ByOther { user, by } => fail(9013, &[("user", user), ("by", by)]),
    }
}

/// A store error that is not a rule of its own.
fn store_failed(e: impl std::fmt::Display) -> ! {
    fail(9003, &[("reason", &e.to_string())])
}

fn uasm_failed(e: UasmError) -> ! {
    match e {
        UasmError::NotFound(k) => fail(1101, &[("key", &k)]),
        UasmError::BadFacet { facet, reason } => fail(1108, &[("facet", &facet), ("reason", &reason)]),
        UasmError::Source { path, reason } => fail(1110, &[("path", &path), ("reason", &reason)]),
        UasmError::Asset(e) => store_failed(e),
    }
}

// ── THE SURFACE ────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(
    name = "aoex-uasm",
    version,
    about = "the uasm family CLI",
    long_about = "The family executor: the one asset register of the estate. An asset is \
                  anything of value; what it is made of is its facets (physical, compute, \
                  software, connectivity, data, autonomy), and what it is called is its class. \
                  Every change of an asset is an event, and nothing in the log is edited or \
                  deleted. pasm and iasm feed the register; discovery streams into it."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Ingest discovery output into the register.
    ///
    /// Discovery output (fndn-asset-entity JSON files: an asset, a
    /// relationship, or a list of assets) goes into the store with its CI
    /// record and its register record. The whole call is one write
    /// transaction: all of it lands, or none of it.
    Ingest(IngestArgs),
    /// One asset, whole: its class, its facets, its gaps and its history.
    Show(ShowArgs),
    /// The register, or the part of it with a facet, of a class, or with gaps.
    List(ListArgs),
    /// Write what an asset is made of.
    #[command(subcommand)]
    Facet(FacetCmd),
    /// The built-in class catalogue: each class and the facets it expects.
    Classes(ClassesArgs),
    /// Unite the assets that share a serial number.
    ///
    /// The serial is the natural join: the same scanner on a nameplate and
    /// in discovery. The asset the register has known longest keeps its
    /// id; every key stays as an alias. `--dry-run true` (the default)
    /// reports what would be merged and changes nothing.
    Merge(MergeArgs),
    /// Take in the register of pasm or the store of iasm.
    ///
    /// A dry run unless `--real true`; idempotent (a second run writes
    /// nothing); the source is never changed. An asset arriving with the
    /// serial of one already held is merged with it; the one known longest keeps its id.
    Migrate(MigrateArgs),
    /// What the store holds: assets, relationships, aliases, events, gaps.
    Stats(StatsArgs),
    /// Relate two assets: `--from A --kind hosted_on --to B` (an event
    /// `related` on the from-asset; a relationship held already gets a new
    /// sighting).
    Relate(RelateArgs),
    /// Remove one relationship of two assets (an event `unrelated` on the
    /// from-asset).
    Unrelate(RelateArgs),
    /// An asset's relationships: what it points to (out) and what points
    /// to it (in).
    Relations(RelationsArgs),
    #[command(hide = true)]
    GenMan(GenManArgs),
    #[command(hide = true)]
    GenSpecsCli(GenSpecsCliArgs),
}

#[derive(Subcommand)]
enum FacetCmd {
    /// Set values of one facet of an asset — added when the asset lacks
    /// it, merged when it has it; every write is an event and names who
    /// wrote it.
    Set(FacetSetArgs),
}

#[derive(clap::Args, Clone)]
struct Common {
    /// The store — one redb file. Empty = `$AO_UASM_STORE`, else the
    /// family's store under the data root (`$AO_DATA/uasm/uasm.redb`).
    #[arg(long, value_name = "STORE", global = true, value_parser = path_or_empty)]
    store: Option<PathBuf>,
    /// How the verb answers on stdout: `json` (default) or `text` (one
    /// readable line per row).
    #[arg(long, value_name = "OUTPUT", global = true, default_value = "json",
          value_parser = ["json", "text"])]
    output: String,
}

/// A path value that may be EMPTY — clap's own PathBuf parser refuses ""
/// as "no value supplied", and an empty store means the family's default.
fn path_or_empty(s: &str) -> Result<PathBuf, String> {
    Ok(PathBuf::from(s))
}

impl Common {
    fn path(&self) -> PathBuf {
        match &self.store {
            Some(p) if !p.as_os_str().is_empty() => p.clone(),
            _ => uasm_stor::default_path(),
        }
    }
    /// Open the store for a write (created when absent).
    fn open(&self) -> UasmStore {
        let path = self.path();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            if let Err(e) = std::fs::create_dir_all(dir) {
                fail(9001, &[("path", &path.display().to_string()), ("reason", &e.to_string())]);
            }
        }
        UasmStore::open(&path)
            .unwrap_or_else(|e| fail(9001, &[("path", &path.display().to_string()), ("reason", &e.to_string())]))
    }
    /// Open the store for a read: a store that does not exist yet reads
    /// as an empty one, and a read never creates it.
    fn open_read(&self) -> UasmStore {
        if self.path().exists() {
            self.open()
        } else {
            UasmStore::in_memory().unwrap_or_else(|e| store_failed(e))
        }
    }
    /// A CHANGING verb: WHO is asking first, then the store; the events
    /// it writes name the account.
    fn open_for_write(&self, family: &str) -> UasmStore {
        let c = accounts::caller(accounts::WRITE, None).unwrap_or_else(|e| refuse_account(&e));
        let s = self.open();
        s.set_family(family);
        s.set_actor(c.user);
        s
    }
    fn report(&self, value: &Value, text: &str) {
        if self.output == "text" {
            println!("{text}");
        } else {
            println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string()));
        }
    }
}

#[derive(clap::Args)]
struct IngestArgs {
    /// The family the creation events name — who produced the files
    #[arg(long, value_name = "FAMILY", default_value = "disc")]
    family: String,
    /// Asset / relationship JSON files; relationships are applied after
    /// all assets, so a call may relate the assets it brings
    #[arg(long, value_name = "FILES", num_args = 1.., required = true)]
    files: Vec<PathBuf>,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct Pick {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID", default_value = "")]
    id: String,
    /// A register code: `namespace:code` (`pasm:PMP-01`)
    #[arg(long, value_name = "CODE", default_value = "")]
    code: String,
    /// A serial: `manufacturer:serial` (`siemens:CT-4711`)
    #[arg(long, value_name = "SERIAL", default_value = "")]
    serial: String,
}

#[derive(clap::Args)]
struct RelateArgs {
    /// The asset the relationship starts at: its id, or the first hex digits of it
    #[arg(long, value_name = "FROM_ID")]
    from_id: String,
    /// What the relationship says (`hosted_on`, `depends_on`, `part_of`,
    /// `connected_to`, `belongs_to`, `member_of` … — the register's kinds)
    #[arg(long, value_name = "KIND")]
    kind: String,
    /// The asset it points to: its id, or the first hex digits of it
    #[arg(long, value_name = "TO_ID")]
    to_id: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct RelationsArgs {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID")]
    id: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ShowArgs {
    #[command(flatten)]
    pick: Pick,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ListArgs {
    /// Only assets with this facet; empty = every asset
    #[arg(long, value_name = "FACET", default_value = "")]
    facet: String,
    /// Only assets of this class; empty = every class
    #[arg(long, value_name = "CLASS", default_value = "")]
    class: String,
    /// `true` = only assets that lack a facet their class expects
    #[arg(long, value_name = "GAPS", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    gaps: bool,
    /// Only assets discovery has not seen for this many days (their last
    /// event from disc or iasm is older); 0 = no filter. An asset no
    /// discovery ever saw (a pasm-only pump) is never stale.
    #[arg(long, value_name = "STALE", default_value_t = 0)]
    stale: u32,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct FacetSetArgs {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID")]
    id: String,
    /// The facet: physical, compute, software, connectivity, data, autonomy
    #[arg(long, value_name = "FACET")]
    facet: String,
    /// A value, `key=value`; repeat it; a dotted key reaches inside
    /// (`meters.hours=120`); a value that reads as JSON is taken as JSON
    #[arg(long = "set", value_name = "SET")]
    set: Vec<String>,
    /// The values as one JSON object in the facet's own shape
    #[arg(long, value_name = "JSON", default_value = "")]
    json: String,
    /// The family the write is evidence from
    #[arg(long, value_name = "FAMILY", default_value = "uasm")]
    family: String,
    /// How sure the evidence is, 0.0–1.0
    #[arg(long, value_name = "CONFIDENCE", default_value_t = 1.0)]
    confidence: f32,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ClassesArgs {
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct MergeArgs {
    /// `true` (default) = report what would be merged, change nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = true)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct MigrateArgs {
    /// Where from: `pasm` (its register file) or `iasm` (its store)
    #[arg(long, value_name = "FROM", value_parser = ["pasm", "iasm"])]
    from: String,
    /// The source: pasm's `assets.json`, or iasm's `iasm.redb`; it is
    /// only read
    #[arg(long, value_name = "SOURCE", value_parser = path_or_empty)]
    source: PathBuf,
    /// `true` = write; `false` (default) = a dry run that reports and
    /// changes nothing
    #[arg(long, value_name = "REAL", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    real: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct StatsArgs {
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct GenManArgs {
    #[arg(long, value_name = "OUTPUT_DIR", default_value = "cli/man")]
    out: PathBuf,
}

#[derive(clap::Args)]
struct GenSpecsCliArgs {
    #[arg(long, value_name = "OUTPUT_FILE", default_value = "specs/run/cli/cli.yaml")]
    out: PathBuf,
}

// ── THE VERBS ──────────────────────────────────────────────────────────

fn facet_kind(s: &str) -> FacetKind {
    FacetKind::parse(s).unwrap_or_else(|| fail(1105, &[("value", s)]))
}

/// `ns:code` / `mfr:serial`, split at the first `:`.
fn pair<'a>(value: &'a str, form: &str) -> (&'a str, &'a str) {
    match value.split_once(':') {
        Some((a, b)) if !a.trim().is_empty() && !b.trim().is_empty() => (a.trim(), b.trim()),
        _ => fail(1104, &[("value", value), ("form", form)]),
    }
}

fn by_id(s: &UasmStore, prefix: &str) -> Asset {
    if prefix.trim().is_empty() {
        fail(1103, &[]);
    }
    let mut found = s.by_id_prefix(prefix).unwrap_or_else(|e| store_failed(e));
    match found.len() {
        1 => found.remove(0),
        0 => fail(1101, &[("key", prefix)]),
        n => fail(1102, &[("prefix", prefix), ("count", &n.to_string())]),
    }
}

fn pick(s: &UasmStore, p: &Pick) -> Asset {
    let given = [&p.id, &p.code, &p.serial].iter().filter(|v| !v.trim().is_empty()).count();
    if given != 1 {
        fail(1103, &[]);
    }
    if !p.id.trim().is_empty() {
        return by_id(s, &p.id);
    }
    let (found, key) = if !p.code.trim().is_empty() {
        let (ns, code) = pair(&p.code, "namespace:code");
        (s.by_code(ns, code), p.code.clone())
    } else {
        let (mfr, serial) = pair(&p.serial, "manufacturer:serial");
        (s.by_serial(mfr, serial), p.serial.clone())
    };
    found.unwrap_or_else(|e| store_failed(e)).unwrap_or_else(|| fail(1101, &[("key", &key)]))
}

/// The summary row of an asset.
fn row(a: &Asset) -> Value {
    json!({
        "id": a.id.to_hex(),
        "name": a.name,
        "class": a.class_code(),
        "facets": a.facet_kinds(),
        "gaps": gaps_of(a),
    })
}

fn text_row(a: &Asset) -> String {
    let facets: Vec<&str> = a.facet_kinds().iter().map(|f| f.as_str()).collect();
    let gaps = match gaps_of(a) {
        Some(g) if !g.is_empty() => format!("  gaps {}", g.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(",")),
        _ => String::new(),
    };
    format!("{}  {:<28} {:<18} {}{}", &a.id.to_hex()[..12], a.name, a.class_code(), facets.join(","), gaps)
}

fn ingest(a: IngestArgs) {
    let mut assets = Vec::new();
    let mut rels = Vec::new();
    for f in &a.files {
        let p = f.display().to_string();
        let text = std::fs::read_to_string(f).unwrap_or_else(|e| fail(9002, &[("path", &p), ("reason", &e.to_string())]));
        // the three accepted shapes in order; on total failure, WHY each
        // shape was rejected — serde names the missing or mistyped field
        let as_asset = serde_json::from_str::<Asset>(&text);
        let as_rel = serde_json::from_str::<Relationship>(&text);
        let as_list = serde_json::from_str::<Vec<Asset>>(&text);
        match (as_asset, as_rel, as_list) {
            (Ok(x), _, _) => assets.push(x),
            (_, Ok(r), _) => rels.push(r),
            (_, _, Ok(list)) => assets.extend(list),
            (Err(ea), Err(er), Err(el)) => fail(
                1112,
                &[("path", &p), ("reason", &format!("as an asset: {ea}; as a relationship: {er}; as a list: {el}"))],
            ),
        }
    }
    let s = a.common.open_for_write(&a.family);
    let (na, nr) = s.ingest(assets, rels).unwrap_or_else(|e| fail(1111, &[("reason", &e.to_string())]));
    let st = s.stats().unwrap_or_else(|e| store_failed(e));
    let n = |v: usize| v.to_string();
    msg(1001, &[
        ("files", &n(a.files.len())),
        ("assets", &n(na)),
        ("relationships", &n(nr)),
        ("total", &n(st.asset_count)),
        ("total_relationships", &n(st.relationship_count)),
    ]);
    a.common.report(
        &json!({ "assets": na, "relationships": nr, "store": { "assets": st.asset_count, "relationships": st.relationship_count } }),
        &format!("ingested {na} asset(s) + {nr} relationship(s); the store holds {} asset(s), {} relationship(s)", st.asset_count, st.relationship_count),
    );
}

fn show(a: ShowArgs) {
    let s = a.common.open_read();
    let asset = pick(&s, &a.pick);
    let history = s.history(&asset.id).unwrap_or_else(|e| store_failed(e));
    let class = uasm_stor::facets::class_of(&asset.class_code());
    let events: Vec<Value> = history
        .iter()
        .map(|(on, e)| {
            let mut v = serde_json::to_value(e).unwrap_or_default();
            if *on != asset.id {
                v["asset"] = json!(on.to_hex());
            }
            v
        })
        .collect();
    msg(1003, &[("id", &asset.id.to_hex()), ("name", &asset.name), ("class", &asset.class_code()), ("events", &events.len().to_string())]);
    let mut text = text_row(&asset);
    for (_, e) in &history {
        text.push_str(&format!("\n  {} {:>3} {:<6} {}", e.at.format("%Y-%m-%d"), e.seq, e.family, e.what));
    }
    a.common.report(
        &json!({
            "id": asset.id.to_hex(),
            "name": asset.name,
            "class": asset.class_code(),
            "class_title": class.as_ref().map(|c| c.title.clone()),
            "facets": asset.facet_kinds(),
            "gaps": gaps_of(&asset),
            "asset": asset,
            "events": events,
            "relationships": relationships_of(&s, &asset.id),
        }),
        &text,
    );
}

/// The families whose events say discovery SAW an asset (`last_seen`).
const SEEN_BY: &[&str] = &["disc", "iasm"];

/// When discovery last saw an asset: its newest event (its own or an
/// absorbed asset's) written by a family of [`SEEN_BY`].
fn last_seen(history: &[(iasf_entity::AssetId, uasm_stor::AssetEvent)]) -> Option<chrono::DateTime<chrono::Utc>> {
    history.iter().filter(|(_, e)| SEEN_BY.contains(&e.family.as_str())).map(|(_, e)| e.at).max()
}

/// Stale: seen, and not within `days` of `now`; `days` 0 = no filter.
fn is_stale(seen: Option<chrono::DateTime<chrono::Utc>>, now: chrono::DateTime<chrono::Utc>, days: u32) -> bool {
    days > 0 && seen.is_some_and(|t| now - t > chrono::Duration::days(i64::from(days)))
}

fn list(a: ListArgs) {
    let want = if a.facet.trim().is_empty() { None } else { Some(facet_kind(&a.facet)) };
    let s = a.common.open_read();
    let assets = s.all_assets().unwrap_or_else(|e| store_failed(e));
    let now = chrono::Utc::now();
    let rows: Vec<(&Asset, Option<chrono::DateTime<chrono::Utc>>)> = assets
        .iter()
        .filter(|x| want.is_none_or(|f| x.has_facet(f)))
        .filter(|x| a.class.trim().is_empty() || x.class_code() == a.class.trim())
        .filter(|x| !a.gaps || gaps_of(x).is_some_and(|g| !g.is_empty()))
        .map(|x| (x, last_seen(&s.history(&x.id).unwrap_or_else(|e| store_failed(e)))))
        .filter(|(_, seen)| a.stale == 0 || is_stale(*seen, now, a.stale))
        .collect();
    msg(1002, &[("count", &rows.len().to_string())]);
    a.common.report(
        &Value::Array(
            rows.iter()
                .map(|(x, seen)| {
                    let mut v = row(x);
                    v["last_seen"] = seen.map(|t| json!(t.to_rfc3339())).unwrap_or(Value::Null);
                    v
                })
                .collect(),
        ),
        &rows
            .iter()
            .map(|(x, seen)| match seen {
                Some(t) if a.stale > 0 => format!("{}  seen {}", text_row(x), t.format("%Y-%m-%d")),
                _ => text_row(x),
            })
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// `key=value` pairs as one JSON object; a dotted key nests.
fn set_values(pairs: &[String]) -> Value {
    let mut out = json!({});
    for p in pairs.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let Some((k, v)) = p.split_once('=') else { fail(1106, &[("pair", p)]) };
        let path: Vec<&str> = k.trim().split('.').map(str::trim).collect();
        if path.iter().any(|s| s.is_empty()) {
            fail(1106, &[("pair", p)]);
        }
        let v = v.trim();
        let value = match serde_json::from_str::<Value>(v) {
            Ok(j) if !j.is_string() => j,
            _ => Value::String(v.to_string()),
        };
        let mut cur = &mut out;
        for (i, seg) in path.iter().enumerate() {
            if i + 1 == path.len() {
                cur[*seg] = value.clone();
            } else {
                if !cur[*seg].is_object() {
                    cur[*seg] = json!({});
                }
                cur = &mut cur[*seg];
            }
        }
    }
    out
}

fn facet_set(a: FacetSetArgs) {
    let kind = facet_kind(&a.facet);
    let mut values = set_values(&a.set);
    if !a.json.trim().is_empty() {
        let j: Value = serde_json::from_str(&a.json).unwrap_or_else(|e| fail(1107, &[("reason", &e.to_string())]));
        if !j.is_object() {
            fail(1107, &[("reason", "a JSON object is { \"key\": value, … }")]);
        }
        values = uasm_stor::merge_json(&j, &values, "", &mut Vec::new());
    }
    if values.as_object().is_none_or(|o| o.is_empty()) {
        fail(1109, &[]);
    }
    let s = a.common.open_for_write(&a.family);
    let asset = by_id(&s, &a.id);
    let asset = s
        .set_facet(&asset.id, kind, values, FacetEvidence::new(a.family.clone(), a.confidence))
        .unwrap_or_else(|e| uasm_failed(e));
    msg(1010, &[("facet", kind.as_str()), ("id", &asset.id.to_hex()), ("name", &asset.name), ("family", &a.family)]);
    a.common.report(&json!({ "id": asset.id.to_hex(), "facet": kind, "asset": asset }), &text_row(&asset));
}

/// A relationship kind by its register name (`hosted_on`).
fn rel_kind(name: &str) -> RelationshipKind {
    serde_json::from_value(Value::String(name.trim().to_string()))
        .unwrap_or_else(|_| fail(1113, &[("kind", name)]))
}

/// One relationship as a row: the kind, the other end's id and name.
fn rel_row(s: &UasmStore, r: &Relationship, other: &iasf_entity::AssetId) -> Value {
    let name = s.get_asset(other).ok().flatten().map(|a| a.name).unwrap_or_default();
    json!({
        "kind": r.kind,
        "id": other.to_hex(),
        "name": name,
        "first_seen": r.first_seen.to_rfc3339(),
        "last_seen": r.last_seen.to_rfc3339(),
    })
}

/// An asset's relationships: `out` (from it) and `in` (to it).
fn relationships_of(s: &UasmStore, id: &iasf_entity::AssetId) -> Value {
    let out = s.relationships_from(id).unwrap_or_else(|e| store_failed(e));
    let inn = s.relationships_to(id).unwrap_or_else(|e| store_failed(e));
    json!({
        "out": out.iter().map(|r| rel_row(s, r, &r.to)).collect::<Vec<_>>(),
        "in": inn.iter().map(|r| rel_row(s, r, &r.from)).collect::<Vec<_>>(),
    })
}

fn relate(a: RelateArgs, add: bool) {
    let kind = rel_kind(&a.kind);
    let s = a.common.open_for_write("uasm");
    let from = by_id(&s, &a.from_id);
    let to = by_id(&s, &a.to_id);
    if from.id == to.id {
        fail(1114, &[("id", &from.id.to_hex())]);
    }
    let k = serde_json::to_value(kind).unwrap_or_default();
    let ks = k.as_str().unwrap_or_default().to_string();
    if add {
        let now = chrono::Utc::now();
        let seen = iasf_entity::ProvenanceRecord::new(iasf_entity::DiscoverySource::Manual, iasf_entity::Fabric::Unknown, 1.0, "uasm");
        let rel = Relationship { from: from.id, to: to.id, kind, provenance: vec![seen], first_seen: now, last_seen: now };
        s.atomically(|st| {
            st.put_relationship(rel)?;
            st.append_event(&from.id, "related", json!({ "kind": ks, "to": to.id.to_hex() }))?;
            Ok(())
        })
        .unwrap_or_else(|e| uasm_failed(e));
        msg(1040, &[("from", &from.name), ("kind", &ks), ("to", &to.name)]);
    } else {
        if s.get_relationship(&from.id, &to.id, kind).unwrap_or_else(|e| store_failed(e)).is_none() {
            fail(1115, &[("from", &from.name), ("kind", &ks), ("to", &to.name)]);
        }
        s.atomically(|st| {
            st.delete_relationship(&from.id, &to.id, kind)?;
            st.append_event(&from.id, "unrelated", json!({ "kind": ks, "to": to.id.to_hex() }))?;
            Ok(())
        })
        .unwrap_or_else(|e| uasm_failed(e));
        msg(1041, &[("from", &from.name), ("kind", &ks), ("to", &to.name)]);
    }
    a.common.report(
        &json!({ "from": from.id.to_hex(), "kind": ks, "to": to.id.to_hex(), "related": add }),
        &format!("{} {} {} {}", from.name, if add { "--" } else { "-/-" }, ks, to.name),
    );
}

fn relations(a: RelationsArgs) {
    let s = a.common.open_read();
    let asset = by_id(&s, &a.id);
    let rels = relationships_of(&s, &asset.id);
    let n = rels["out"].as_array().map_or(0, Vec::len) + rels["in"].as_array().map_or(0, Vec::len);
    msg(1042, &[("id", &asset.id.to_hex()), ("name", &asset.name), ("count", &n.to_string())]);
    let mut text = Vec::new();
    for r in rels["out"].as_array().into_iter().flatten() {
        text.push(format!("out  {:<16} {}  {}", r["kind"].as_str().unwrap_or(""), &r["id"].as_str().unwrap_or("")[..12.min(r["id"].as_str().unwrap_or("").len())], r["name"].as_str().unwrap_or("")));
    }
    for r in rels["in"].as_array().into_iter().flatten() {
        text.push(format!("in   {:<16} {}  {}", r["kind"].as_str().unwrap_or(""), &r["id"].as_str().unwrap_or("")[..12.min(r["id"].as_str().unwrap_or("").len())], r["name"].as_str().unwrap_or("")));
    }
    a.common.report(&json!({ "id": asset.id.to_hex(), "name": asset.name, "relationships": rels }), &text.join("\n"));
}

fn classes(a: ClassesArgs) {
    let all = builtin_classes();
    msg(1004, &[("count", &all.len().to_string())]);
    let text = all
        .iter()
        .map(|c| format!("{:<18} {:<26} {}", c.code, c.title, c.expects.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(",")))
        .collect::<Vec<_>>()
        .join("\n");
    a.common.report(&serde_json::to_value(&all).unwrap_or_default(), &text);
}

fn merge(a: MergeArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("uasm") };
    let groups = s.merge_by_serial(a.dry_run).unwrap_or_else(|e| uasm_failed(e));
    let n_assets: usize = groups.iter().map(|g| g.absorbed.len() + 1).sum();
    for g in &groups {
        for c in &g.conflicts {
            msg(1022, &[("serial", &g.serial), ("conflict", c)]);
        }
    }
    let (g, n) = (groups.len().to_string(), n_assets.to_string());
    if groups.is_empty() {
        msg(1023, &[]);
    } else if a.dry_run {
        msg(1020, &[("groups", &g), ("assets", &n)]);
    } else {
        msg(1021, &[("groups", &g), ("assets", &n)]);
    }
    let text = groups
        .iter()
        .map(|x| format!("{}  {} ({}) ← {}", x.serial, &x.primary[..12], x.primary_name, x.absorbed.iter().map(|h| &h[..12]).collect::<Vec<_>>().join(", ")))
        .collect::<Vec<_>>()
        .join("\n");
    a.common.report(&json!({ "dry_run": a.dry_run, "groups": groups }), &text);
}

fn migrate(a: MigrateArgs) {
    let s = if a.real { a.common.open_for_write("uasm") } else { a.common.open_read() };
    let r = match a.from.as_str() {
        "pasm" => s.migrate_from_pasm(&a.source, a.real),
        _ => s.migrate_from_iasm(&a.source, a.real),
    }
    .unwrap_or_else(|e| uasm_failed(e));
    for m in &r.merged {
        msg(1033, &[("asset", &m.asset), ("into", &m.into), ("by", &m.by)]);
    }
    for c in &r.conflicts {
        msg(1032, &[("conflict", c)]);
    }
    let n = |v: usize| v.to_string();
    let params = [
        ("from", r.from.clone()),
        ("source", r.source.clone()),
        ("read", n(r.read)),
        ("would_write", n(r.would_write)),
        ("written", n(r.written)),
        ("already_present", n(r.already_present)),
        ("merged", n(r.merged.len())),
        ("conflicts", n(r.conflicts.len())),
    ];
    let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    msg(if a.real { 1031 } else { 1030 }, &params);
    let text = format!(
        "{} from {}: read {}, {} {}, already present {}, merged {}, conflicts {}",
        if a.real { "migrated" } else { "dry run" },
        r.from,
        r.read,
        if a.real { "written" } else { "would write" },
        if a.real { r.written } else { r.would_write },
        r.already_present,
        r.merged.len(),
        r.conflicts.len()
    );
    a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &text);
}

fn stats(a: StatsArgs) {
    let s = a.common.open_read();
    let st = s.stats().unwrap_or_else(|e| store_failed(e));
    let events = s.event_count().unwrap_or_else(|e| store_failed(e));
    let gaps = s.gaps().unwrap_or_else(|e| uasm_failed(e)).len();
    let assets = s.all_assets().unwrap_or_else(|e| store_failed(e));
    let mut by_class = std::collections::BTreeMap::<String, usize>::new();
    let mut by_facet = std::collections::BTreeMap::<String, usize>::new();
    for x in &assets {
        *by_class.entry(x.class_code()).or_default() += 1;
        for f in x.facet_kinds() {
            *by_facet.entry(f.as_str().to_string()).or_default() += 1;
        }
    }
    let n = |v: usize| v.to_string();
    msg(1005, &[
        ("assets", &n(st.asset_count)),
        ("relationships", &n(st.relationship_count)),
        ("aliases", &n(st.identity_alias_count)),
        ("events", &n(events)),
        ("gaps", &n(gaps)),
    ]);
    let mut text = format!(
        "assets: {}\nrelationships: {}\nidentity aliases: {}\nevents: {}\nassets with gaps: {}",
        st.asset_count, st.relationship_count, st.identity_alias_count, events, gaps
    );
    for (c, k) in &by_class {
        text.push_str(&format!("\n  class {c}: {k}"));
    }
    for (f, k) in &by_facet {
        text.push_str(&format!("\n  facet {f}: {k}"));
    }
    a.common.report(
        &json!({
            "assets": st.asset_count,
            "relationships": st.relationship_count,
            "identity_aliases": st.identity_alias_count,
            "events": events,
            "gaps": gaps,
            "by_class": by_class,
            "by_facet": by_facet,
        }),
        &text,
    );
}

// ── THE GENERATORS ─────────────────────────────────────────────────────

fn gen_man(a: GenManArgs) {
    std::fs::create_dir_all(&a.out).unwrap_or_else(|e| {
        eprintln!("aoex-uasm: create {}: {e}", a.out.display());
        std::process::exit(1)
    });
    let mut n = 0usize;
    render_man(&command_spec::clap_bridge::with_policy(Cli::command(), "uasm"), &a.out, None, &mut n);
    println!("wrote {n} man page(s) to {}", a.out.display());
}

/// One page per command, named `aoex-uasm-<verb>.1` — the fleet's shape.
fn render_man(cmd: &clap::Command, out: &std::path::Path, prefix: Option<&str>, count: &mut usize) {
    let stem = match prefix {
        Some(p) => format!("{p}-{}", cmd.get_name()),
        None => cmd.get_name().to_string(),
    };
    let mut buf = Vec::new();
    if clap_mangen::Man::new(cmd.clone()).render(&mut buf).is_err() {
        eprintln!("aoex-uasm: render {stem}");
        std::process::exit(1)
    }
    if let Err(e) = std::fs::write(out.join(format!("{stem}.1")), buf) {
        eprintln!("aoex-uasm: write {stem}.1: {e}");
        std::process::exit(1)
    }
    *count += 1;
    for sub in cmd.get_subcommands() {
        if sub.is_hide_set() {
            continue;
        }
        render_man(sub, out, Some(&stem), count);
    }
}

fn gen_specs_cli(a: GenSpecsCliArgs) {
    let spec = command_spec::clap_bridge::dump(&Cli::command(), "uasm", "aoex-uasm", true);
    let yaml = serde_yaml::to_string(&spec).unwrap_or_else(|e| {
        eprintln!("aoex-uasm: gen-specs-cli: {e}");
        std::process::exit(1)
    });
    // `facet` has subcommands: stamped `compiled: true` (the structural
    // default) so the surface codegen knows its kind
    let yaml = command_spec::stamp_kind_markers(&yaml, &[], &[]);
    if let Some(d) = a.out.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&a.out, yaml).unwrap_or_else(|e| {
        eprintln!("aoex-uasm: write {}: {e}", a.out.display());
        std::process::exit(1)
    });
    println!("wrote {}", a.out.display());
}

fn main() -> anyhow::Result<()> {
    // The bare workflow verbs go through the shared family router: a verb
    // with a card runs as its workflow (the engine, the GUI's command
    // window), `--yaml` prints the resolved workflow instead. `false` =
    // run the compiled implementation below.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if router().route(&argv)? {
        return Ok(());
    }
    match command_spec::clap_bridge::parse_nested_help_from::<Cli, _, _>(argv).cmd {
        Cmd::Ingest(a) => ingest(a),
        Cmd::Show(a) => show(a),
        Cmd::List(a) => list(a),
        Cmd::Facet(FacetCmd::Set(a)) => facet_set(a),
        Cmd::Classes(a) => classes(a),
        Cmd::Merge(a) => merge(a),
        Cmd::Migrate(a) => migrate(a),
        Cmd::Stats(a) => stats(a),
        Cmd::Relate(a) => relate(a, true),
        Cmd::Unrelate(a) => relate(a, false),
        Cmd::Relations(a) => relations(a),
        Cmd::GenMan(a) => gen_man(a),
        Cmd::GenSpecsCli(a) => gen_specs_cli(a),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clap_tree_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn every_visible_subcommand_is_a_routable_verb_and_back() {
        let cmd = Cli::command();
        let subs: Vec<String> =
            cmd.get_subcommands().filter(|s| !s.is_hide_set()).map(|s| s.get_name().to_string()).collect();
        for s in &subs {
            assert!(UASM_VERBS.contains(&s.as_str()), "subcommand {s} is not a routable verb");
        }
        for v in UASM_VERBS {
            assert!(subs.iter().any(|s| s == v), "verb {v} has no subcommand");
        }
    }

    #[test]
    fn every_verb_carries_a_card() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/run/wf/base");
        for v in UASM_VERBS {
            let p = dir.join(format!("{v}.yaml"));
            assert!(p.is_file(), "verb {v} has no card at {}", p.display());
        }
    }

    #[test]
    fn the_facet_card_dispatches_set() {
        let card = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/run/wf/base/facet.yaml"),
        )
        .expect("the facet card");
        assert!(card.contains("when: 'vars.SUBCOMMAND == \"set\"'") && card.contains("aoex uasm facet set "));
        assert!(card.contains("when: otherwise"), "the card has no otherwise arm");
        // the CLI requires --id and --facet: the card says so before the run
        assert!(card.contains("ID: {required: true}") && card.contains("FACET: {required: true}"));
    }

    /// The scenario fixtures are real fndn documents, and each asset's id
    /// is the one its primary identity gives.
    #[test]
    fn the_scenario_fixtures_are_asset_documents() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures");
        for f in ["web-01.json", "db-01.json", "ct-console.json"] {
            let a: Asset = serde_json::from_str(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap();
            assert_eq!(a.id, iasf_entity::AssetId::from_identity(&a.primary_identity), "{f}");
        }
        for f in ["rel-db-on-web.json", "rel-ghost.json"] {
            let _: Relationship = serde_json::from_str(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap();
        }
    }

    #[test]
    fn stale_means_seen_and_not_within_the_days() {
        let now = chrono::Utc::now();
        let old = Some(now - chrono::Duration::days(10));
        let fresh = Some(now - chrono::Duration::hours(2));
        assert!(is_stale(old, now, 7));
        assert!(!is_stale(old, now, 30));
        assert!(!is_stale(fresh, now, 1));
        assert!(!is_stale(None, now, 1), "never seen by discovery is never stale");
        assert!(!is_stale(old, now, 0), "0 = no filter");
    }

    #[test]
    fn set_values_build_one_object() {
        let v = set_values(&["serial=SN-1".into(), "meters.hours=120".into(), "mass_kg=12.5".into(), "".into()]);
        assert_eq!(v, json!({ "serial": "SN-1", "meters": { "hours": 120 }, "mass_kg": 12.5 }));
        let v = set_values(&["kinds=[\"images\"]".into(), "classification=health".into()]);
        assert_eq!(v, json!({ "kinds": ["images"], "classification": "health" }));
    }

    #[test]
    fn the_message_catalog_parses_and_carries_every_number_the_code_emits() {
        let cat = msgh_lib::Catalog::from_yaml(MSG_CATALOG).expect("the catalog parses");
        let src = include_str!("main.rs");
        let mut numbers: Vec<u16> = Vec::new();
        for pat in ["msg(", "fail("] {
            for (i, _) in src.match_indices(pat) {
                let rest = &src[i + pat.len()..];
                let rest = rest.strip_prefix("if a.real { ").unwrap_or(rest);
                let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
                if end > 0 {
                    if let Ok(n) = rest[..end].parse::<u16>() {
                        numbers.push(n);
                    }
                }
            }
        }
        assert!(numbers.len() > 20, "the emitted numbers were not found: {numbers:?}");
        for n in numbers {
            assert!(cat.messages.contains_key(&n), "message {n} is emitted but not in the catalog");
        }
        // and every catalogued number is emitted somewhere
        for n in cat.messages.keys() {
            assert!(src.contains(&format!("{n}")), "message {n} is catalogued but never emitted");
        }
    }
}
