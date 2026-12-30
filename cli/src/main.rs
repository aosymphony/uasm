//! # aoex-asum — the universal asset management CLI
//!
//! asum holds the one asset register of the estate (ISO 55000: an asset is
//! anything of value to the organization).
//! There is no physical/ICT split in it: what an asset is made of is its
//! facets (physical, compute, software, connectivity, data, autonomy), and
//! what it is called is its class.
//! aspm (the property activities) and asim (the ICT activities) feed it.
//!
//! Every verb carries a card under `specs/run/wf/base/<verb>.yaml`; the
//! shared family router (`command_spec::router`) runs a card through the
//! workflow engine, and what is left here is the compiled implementation
//! of each verb.
//!
//! The store, the events, the facets, the merge and the migration live in
//! `asum-lib-stor`; this file is the surface: clap flags in, catalogued
//! messages and one JSON (or text) report out.
//!
//! A changing verb (`ingest`, `set facet`, a real `merge`, a real
//! `migrate`) asks the account plane for its caller first (`accounts`),
//! and the events it writes name that account.

use std::path::{Path, PathBuf};

use clap::{CommandFactory, Parser, Subcommand};
use ifas_entity::store::AssetStore;
use ifas_entity::{Asset, FacetEvidence, FacetKind, Relationship};
use serde_json::{json, Value};
use asum_stor::manage::{is_stale, last_sighting};
use asum_stor::classes::{Attribute, Lacks};
use asum_stor::{AsumError, AsumStore};

mod accounts;
mod tenants;

/// The verb → card surface, built from `specs/run/cli/cli.yaml` at COMPILE
/// time by the shared codegen (ao-clap `surface_gen`): the binary carries
/// the knowledge, never the yaml.
mod surface {
    include!(concat!(env!("OUT_DIR"), "/surface_gen.rs"));
}

/// Every verb the family router knows.
const ASUM_VERBS: &[&str] = &["ingest", "show", "list", "set", "classes", "merge", "split", "migrate", "stats", "define", "delete", "reconcile", "verify", "subscriptions", "deliver", "diff", "import", "export", "models"];

fn router() -> command_spec::router::Family {
    command_spec::router::Family {
        name: "asum",
        env_prefix: "ASUM",
        share_dir: "ao-asum",
        spec_path: "specs/run/cli/cli.yaml",
        routable_verbs: ASUM_VERBS,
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
// message handler: `ASUM1001S 12:00:03 2 file(s) ingested …` on stderr and
// a JSONL record in the family's message file. The catalog rides in the
// binary.
const MSG_CATALOG: &str = include_str!("../../specs/msgs/messages.yaml");
static MSG: std::sync::Mutex<Option<msgh_lib::Handler>> = std::sync::Mutex::new(None);

/// The command a message names: the verb, with its object under `set`
/// (`set facet`).
fn command_words() -> String {
    std::env::args().skip(1).take_while(|a| !a.starts_with('-')).take(2).collect::<Vec<_>>().join(" ")
}

fn msg(number: u16, params: &[(&str, &str)]) {
    let mut g = MSG.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let h = msgh_lib::Handler::from_env("asum")
            .unwrap_or_else(|_| msgh_lib::Handler::with_sinks("asum", vec![Box::new(msgh_lib::StderrSink)]));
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
    eprintln!("[asum] #{number} {text}");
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
        // the strict gate's caller never asks for four eyes
        accounts::Refused::NeedsApproval { .. } | accounts::Refused::Approval { .. } | accounts::Refused::SelfApproval { .. } => unreachable!("four eyes are not this gate's"),
    }
}

/// A store error that is not a rule of its own.
fn store_failed(e: impl std::fmt::Display) -> ! {
    fail(9003, &[("reason", &e.to_string())])
}

fn asum_failed(e: AsumError) -> ! {
    match e {
        AsumError::NotFound(k) => fail(1101, &[("key", &k)]),
        AsumError::BadFacet { facet, reason } => fail(1108, &[("facet", &facet), ("reason", &reason)]),
        AsumError::Source { path, reason } => fail(1110, &[("path", &path), ("reason", &reason)]),
        AsumError::Refused(reason) => fail(1116, &[("reason", &reason)]),
        AsumError::Asset(e) => store_failed(e),
    }
}

// ── THE SURFACE ────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(
    name = "aoex-asum",
    version,
    about = "the asum family CLI",
    long_about = "The family executor: the one asset register of the estate. An asset is \
                  anything of value; what it is made of is its facets (physical, compute, \
                  software, connectivity, data, autonomy), and what it is called is its class. \
                  Every change of an asset is an event, and nothing in the log is edited or \
                  deleted. aspm and asim feed the register; discovery streams into it."
)]
struct Cli {
    /// The organisation whose register this is, on an estate that keeps its
    /// organisations apart (setting asum.tenants.separate); empty = the
    /// account's own. Only a role of asum.tenants.across-roles names another
    #[arg(long, value_name = "TENANT", global = true, default_value = "")]
    tenant: String,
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
    /// The register, or the part of it with a facet, of a class, with
    /// gaps, or that filters over any field match — today, or as of a past
    /// day; `list identification-rule`: the estate's identification rules;
    /// `list places`: the places.
    List(ListArgs),
    /// Set: facet (write what an asset is made of), authority (whose word
    /// counts for a field).
    #[command(subcommand)]
    Set(SetCmd),
    /// Reconcile the register by the estate's rules.
    ///
    /// Unites the assets the identification rules make one — where two of
    /// them hold different values of a guarded field (manufacturer, model,
    /// serial, place, mass), the value of the source with the authority is
    /// kept, not the older asset's — and decides every open review the
    /// authority decides. `--dry-run true` (the default) reports what it
    /// would do and changes nothing.
    Reconcile(ReconcileArgs),
    /// The classes: the built-in catalogue and the estate's own, each with
    /// the facets it expects and the attributes of its own.
    Classes(ClassesArgs),
    /// The hardware model catalogue: the manufacturers with their aliases
    /// and the models with their specifications.
    Models(ModelsArgs),
    /// Define: class (an estate class, its facets and attributes),
    /// subscription, manufacturer, model, place (a site, a building, a
    /// room), identification-rule (when two assets are one).
    #[command(subcommand)]
    Define(DefineCmd),
    /// Delete: class (an estate class no asset is of), place, subscription,
    /// identification-rule.
    #[command(subcommand)]
    Delete(DeleteCmd),
    /// Unite the assets that are one by the estate's rules.
    ///
    /// Without rules of its own the estate has one: the same serial number,
    /// on a nameplate and in discovery. `aoex asim import rules` names other
    /// keys. The asset the register has known longest keeps its
    /// id; every key stays as an alias. `--dry-run true` (the default)
    /// reports what would be merged and changes nothing.
    Merge(MergeArgs),
    /// Split keys off an asset into an asset of their own — a wrong merge
    /// undone: the asset a merge took in comes back as the merge found
    /// it, with the named keys. `--dry-run true` (the default) reports
    /// and changes nothing.
    Split(SplitArgs),
    /// Take in the register of aspm or the store of asim.
    ///
    /// A dry run unless `--real true`; the source is never changed. A run
    /// over an unchanged source writes nothing; a further run from aspm
    /// brings the assets taken in up to date with what aspm says now. An
    /// asset arriving with the serial of one already held is merged with
    /// it; the one known longest keeps its id.
    Migrate(MigrateArgs),
    /// What the store holds: assets, relationships, aliases, events, gaps.
    Stats(StatsArgs),
    /// Import: assets (a CSV table, all rows or none).
    #[command(subcommand)]
    Import(ImportCmd),
    /// Export: assets (the register or a part of it as CSV or JSON).
    #[command(subcommand)]
    Export(ExportCmd),
    /// What changed in the register between two days: the assets added,
    /// those that left it (retired, merged away) and those changed, with
    /// the fields that changed — read from the event log.
    Diff(DiffArgs),
    /// The subscriptions: which register events go where, and what is
    /// still queued for each.
    Subscriptions(SubscriptionsArgs),
    /// Deliver: events (send what the outbox holds; what fails stays).
    #[command(subcommand)]
    Deliver(DeliverCmd),
    /// Verify: asset (the stored asset against its event log), history
    /// (the log against its seal).
    #[command(subcommand)]
    Verify(VerifyCmd),
    #[command(hide = true)]
    GenMan(GenManArgs),
    #[command(hide = true)]
    GenSpecsCli(GenSpecsCliArgs),
}

#[derive(Subcommand)]
enum SetCmd {
    /// Set values of one facet of an asset — added when the asset lacks
    /// it, merged when it has it; every write is an event and names who
    /// wrote it.
    Facet(FacetSetArgs),
    /// Set attribute values of an asset, each checked against its class:
    /// an attribute the class does not name, or a value not of its type,
    /// is refused. Every write is an event.
    Attributes(AttributesSetArgs),
    /// Make one source the authority for a field: its value is kept over
    /// every other source's, in a feed and in a reconcile, and nobody is
    /// asked.
    Authority(AuthorityArgs),
}

#[derive(Subcommand)]
enum ImportCmd {
    /// Import models into the catalogue from the device-type files of the
    /// NetBox library (YAML: manufacturer, model, part_number, the rest as
    /// the specifications), every file or none.
    Models(ImportModelsArgs),
    /// Import assets of any class from a CSV table: one asset per row, by
    /// its code, serial or FQDN; names, classes, tags, facet values and
    /// class attributes by column. All rows or none; `--dry-run true`
    /// checks every row against the register and writes nothing.
    Assets(ImportAssetsArgs),
    /// Import the handover of a building, a COBie workbook (.xlsx): the
    /// facility, its floors and spaces as places, its types as models, its
    /// components as assets with serial, model and place. All rows or none;
    /// `--dry-run true` checks every row and writes nothing.
    Cobie(ImportCobieArgs),
}

#[derive(Subcommand)]
enum ExportCmd {
    /// Export the register, or the assets of a class, with a facet or that
    /// filters match, as CSV (the columns the import reads) or JSON.
    Assets(ExportAssetsArgs),
    /// Export the model catalogue as device-type files in the layout of
    /// the NetBox library (`<Manufacturer>/<slug>.yaml`): the files
    /// `aoex asim dc model import` and `import models` read — one catalogue
    /// feeds the data-centre model library and another register.
    Models(ExportModelsArgs),
}

#[derive(Subcommand)]
enum DeliverCmd {
    /// Deliver the register events the outbox holds to their subscriptions;
    /// a delivered event leaves the outbox, a failed one stays and is
    /// counted. A changing command delivers by itself after its commit;
    /// this is the retry.
    Events(DeliverEventsArgs),
}

#[derive(Subcommand)]
enum DefineCmd {
    /// Define an estate class beside the built-in catalogue: the facets
    /// an asset of it is expected to have and the attributes of its own
    /// (a required one an asset lacks is a gap). Defining it again
    /// replaces it.
    Class(DefineClassArgs),
    /// Define a subscription: the register events it wants and where they
    /// go — an `http(s)://` URL (a signed POST), `wfen:<command>` (an
    /// `aoex` command started with the event in `ASUM_EVENT`) or
    /// `file:<path>` (one JSON line each). Defining it again replaces it.
    Subscription(DefineSubscriptionArgs),
    /// Define a manufacturer of the model catalogue and the names it goes
    /// by (`--aliases HPE,hp`); a name compares without case, blanks or
    /// punctuation. An alias another manufacturer goes by is refused.
    Manufacturer(DefineManufacturerArgs),
    /// Define a model of the catalogue with its part number and its
    /// specifications; once the catalogue holds a model, an asset whose
    /// physical facet names a model it does not know has a gap.
    Model(DefineModelArgs),
    /// Define (or replace, by name) an identification rule: two assets
    /// that hold the same value for every key of it are one. Of two
    /// assets, the first rule by priority that finds a value of every key
    /// on both sides decides — one when they agree, two when they differ.
    IdentificationRule(DefineRuleArgs),
    /// Define a place: a site, a building, a floor, a room or a zone, and
    /// the place it lies in. An asset is there when its `physical.place`
    /// is the place's code or one of its aliases — what plnt, asim or aspm
    /// call it. Defining it again replaces it.
    Place(DefinePlaceArgs),
}

#[derive(Subcommand)]
enum DeleteCmd {
    /// Delete an estate class; refused while an asset is of it, and for a
    /// built-in class.
    Class(DeleteClassArgs),
    /// Delete a subscription and what is still queued for it.
    Subscription(DeleteSubscriptionArgs),
    /// Delete an identification rule.
    IdentificationRule(DeleteRuleArgs),
    /// Delete a place; refused while another place lies in it or an asset
    /// is at it.
    Place(DeletePlaceArgs),
}

#[derive(Subcommand)]
enum ListCmd {
    /// The estate's identification rules in the order they are asked,
    /// the values that say nothing, and the fields with an authority.
    IdentificationRule(ListRuleArgs),
    /// The places — sites, buildings, floors, rooms, zones — each under the
    /// one it lies in, with the assets at it and in all of it.
    Places(ListPlacesArgs),
}

#[derive(Subcommand)]
enum VerifyCmd {
    /// Check that the stored asset is what its event log says — every
    /// event keeps the asset as it left it; a write that left no event
    /// shows as drift. Changes nothing.
    Asset(VerifyAssetArgs),
    /// Check that an asset's event log is as it was written: every event
    /// is sealed with the hash of the one before it and of the state it
    /// left; a changed or missing event or state is found. Changes nothing.
    History(VerifyHistoryArgs),
}

#[derive(clap::Args, Clone)]
struct Common {
    /// The store — one redb file. Empty = `$AO_ASUM_STORAGE_REGISTER`, else the
    /// family's store under the data root (`$AO_DATA/asum/asum.redb`).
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
    /// The store: `--store`, else the estate's register — or, where the
    /// estate keeps its organisations apart, the organisation's beside it
    /// (the account decides; a refusal ends the run).
    fn path(&self) -> PathBuf {
        tenants::ORGANISATIONS.store(asum_stor::default_path(), self.store.as_deref())
    }
    /// Open the store for a write (created when absent).
    fn open(&self) -> AsumStore {
        let path = self.path();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            if let Err(e) = std::fs::create_dir_all(dir) {
                fail(9001, &[("path", &path.display().to_string()), ("reason", &e.to_string())]);
            }
        }
        AsumStore::open(&path)
            .unwrap_or_else(|e| fail(9001, &[("path", &path.display().to_string()), ("reason", &e.to_string())]))
    }
    /// Open the store for a read: a store that does not exist yet reads
    /// as an empty one, and a read never creates it.
    fn open_read(&self) -> AsumStore {
        // an error of the store is said by the opening
        if fndn_prim::shared::exists(&self.path()).unwrap_or(true) {
            self.open()
        } else {
            AsumStore::in_memory().unwrap_or_else(|e| store_failed(e))
        }
    }
    /// A CHANGING verb: WHO is asking first, then the store; the events
    /// it writes name the account.
    fn open_for_write(&self, family: &str) -> AsumStore {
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

/// THE MUST SET (a required ArgGroup — the spec's `required_one_of`): the
/// asset, by one of its keys.
#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("key").args(["id", "code", "serial"]).required(true)))]
struct Pick {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID")]
    id: Option<String>,
    /// A register code: `namespace:code` (`aspm:PMP-01`)
    #[arg(long, value_name = "CODE")]
    code: Option<String>,
    /// A serial: `manufacturer:serial` (`siemens:CT-4711`)
    #[arg(long, value_name = "SERIAL")]
    serial: Option<String>,
}

#[derive(clap::Args)]
struct ShowArgs {
    #[command(flatten)]
    pick: Pick,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
struct ListArgs {
    #[command(subcommand)]
    what: Option<ListCmd>,
    /// Only assets with this facet; empty = every asset
    #[arg(long, value_name = "FACET", default_value = "")]
    facet: String,
    /// Only assets of this class; empty = every class
    #[arg(long, value_name = "CLASS", default_value = "")]
    class: String,
    /// Only assets at this place (its code or an alias, `list places`); empty = every place
    #[arg(long, value_name = "PLACE", default_value = "")]
    place: String,
    /// With `--place`: `true` = the assets of every place in it too, `false` = only its own
    #[arg(long, value_name = "BELOW", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = true)]
    below: bool,
    /// `true` = only assets that lack a facet or a required attribute their class expects
    #[arg(long, value_name = "GAPS", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    gaps: bool,
    /// Only assets discovery saw once and has not seen for this many days;
    /// 0 = no filter. An asset no discovery ever saw is never stale
    #[arg(long, value_name = "STALE", default_value_t = 0)]
    stale: u32,
    /// A filter over any field, `FIELD OP VALUE` — `physical.manufacturer=Siemens`,
    /// `software.firmware<2.4`, `name~pump`, `attributes.udi!=`; OP is =, !=,
    /// <, <=, >, >= or ~ (contains); repeat it (all must match)
    #[arg(long = "where", value_name = "WHERE")]
    filters: Vec<String>,
    /// The register as of this day (`YYYY-MM-DD`, its end) or moment
    /// (RFC 3339), read from the event log; empty = now
    #[arg(long, value_name = "AT", default_value = "")]
    at: String,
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
    /// The values as one JSON object in the facet's own shape, merged
    /// with the `--set` values (a `--set` value wins); empty = the `--set`
    /// values alone
    #[arg(long, value_name = "JSON", default_value = "")]
    json: String,
    /// The family the write is evidence from
    #[arg(long, value_name = "FAMILY", default_value = "asum")]
    family: String,
    /// How sure the evidence is, 0.0–1.0
    #[arg(long, value_name = "CONFIDENCE", default_value_t = 1.0)]
    confidence: f32,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DefineRuleArgs {
    /// The rule's name (a rule of the same name is replaced)
    #[arg(long, value_name = "NAME")]
    name: String,
    /// The keys, comma-separated, all of which must agree: serial, fqdn,
    /// mac, ip, wwn, guid, cloud, name, class, manufacturer, model, place
    #[arg(long, value_name = "KEYS", value_delimiter = ',', num_args = 1.., required = true)]
    keys: Vec<String>,
    /// The class the rule holds for (both assets of it); empty = every class
    #[arg(long, value_name = "CLASS", default_value = "")]
    class: String,
    /// The lower, the earlier the rule is asked
    #[arg(long, value_name = "PRIORITY", default_value_t = asum_stor::rules::DEFAULT_PRIORITY)]
    priority: u32,
    /// `true` = report the rule and what the rules would unite then,
    /// change nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DeleteRuleArgs {
    /// The rule's name
    #[arg(long, value_name = "NAME")]
    name: String,
    /// `true` = report what would be deleted, change nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ListRuleArgs {}

#[derive(clap::Args)]
struct AuthorityArgs {
    /// The field: `physical.place` (manufacturer, model, serial, place,
    /// mass_kg), `physical` = every guarded field of the facet, `*` = every
    /// guarded field
    #[arg(long, value_name = "FACET")]
    facet: String,
    /// The source whose value counts: a family (disc, asim, aspm), `manual`
    /// (what people write: set facet, a decided review), or `none` = take
    /// the authority away
    #[arg(long, value_name = "SOURCE")]
    source: String,
    /// `true` = report what would change, change nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ReconcileArgs {
    /// `true` (default) = report what would be united and decided, change
    /// nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = true)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ClassesArgs {
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DefineClassArgs {
    /// The class code: lower-case letters, digits and `-` (`infusion-pump`);
    /// a built-in code is refused
    #[arg(long, value_name = "CODE")]
    code: String,
    /// What the class is called; empty = its code
    #[arg(long, value_name = "TITLE", default_value = "")]
    title: String,
    /// The facets an asset of the class is expected to have, a comma list
    /// (`physical,connectivity`); empty = none
    #[arg(long, value_name = "EXPECTS", default_value = "")]
    expects: String,
    /// An attribute of the class, `name[:type][:required]` — type `text`
    /// (the default), `number`, `bool` or `date`; repeat it (`--attribute
    /// udi:text:required --attribute safety-class`)
    #[arg(long, value_name = "ATTRIBUTE")]
    attribute: Vec<String>,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DefineSubscriptionArgs {
    /// The subscription's name: letters, digits, `-` and `_`
    #[arg(long, value_name = "NAME")]
    name: String,
    /// The events it wants, a comma list (`created,facet-set,merged,facet-conflict`); `*` = every event
    #[arg(long, value_name = "ON")]
    on: String,
    /// Where they go: `https://…` (loopback may be `http://`), `wfen:<command>`, `file:<absolute path>`
    #[arg(long, value_name = "TO")]
    to: String,
    /// The environment variable holding the key an HTTP delivery is signed
    /// with (`X-AO-Signature: sha256=…` over `<timestamp>.<body>`); empty = unsigned
    #[arg(long = "secret-env", value_name = "SECRET_ENV", default_value = "")]
    secret_env: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DeleteSubscriptionArgs {
    /// The subscription's name
    #[arg(long, value_name = "NAME")]
    name: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct SubscriptionsArgs {
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DeliverEventsArgs {
    /// `true` = report what would be delivered, send nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DeleteClassArgs {
    /// The estate class's code
    #[arg(long, value_name = "CODE")]
    code: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct AttributesSetArgs {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID")]
    id: String,
    /// A value, `name=value`; repeat it; the class names the attributes
    #[arg(long = "set", value_name = "SET", required = true)]
    set: Vec<String>,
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
struct SplitArgs {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID")]
    id: String,
    /// The keys to split off, as `show` names them (`fqdn:web-02.example.com`,
    /// `serial:siemens/CT-4711`); its primary key stays
    #[arg(long, value_name = "KEYS", num_args = 1.., required = true)]
    keys: Vec<String>,
    /// `true` (default) = report what would be split, change nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = true)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct MigrateArgs {
    /// Where from: `aspm` (its register file) or `asim` (its store)
    #[arg(long, value_name = "FROM", value_parser = migrate_source)]
    from: String,
    /// The source: aspm's register file, or asim's `asim.redb`; it is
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

/// THE MUST SET: one asset, or all of them.
#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("which").args(["id", "all"]).required(true)))]
struct VerifyAssetArgs {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID")]
    id: Option<String>,
    /// `true` = every asset the log knows, retired and merged-away ones included
    #[arg(long, value_name = "ALL", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set)]
    all: Option<bool>,
    #[command(flatten)]
    common: Common,
}

/// THE MUST SET: one asset's log, or every log.
#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("which").args(["id", "all"]).required(true)))]
struct VerifyHistoryArgs {
    /// The asset's id, or the first hex digits of it
    #[arg(long, value_name = "ID")]
    id: Option<String>,
    /// `true` = every asset the log knows, retired and merged-away ones included
    #[arg(long, value_name = "ALL", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set)]
    all: Option<bool>,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DiffArgs {
    /// The earlier day (`YYYY-MM-DD`, its end) or moment (RFC 3339)
    #[arg(long, value_name = "FROM")]
    from: String,
    /// The later day or moment; empty = now
    #[arg(long, value_name = "TO", default_value = "")]
    to: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DefineManufacturerArgs {
    /// The manufacturer's name in the catalogue
    #[arg(long, value_name = "NAME")]
    name: String,
    /// The other names it goes by, a comma list; empty = none
    #[arg(long, value_name = "ALIASES", default_value = "")]
    aliases: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DefinePlaceArgs {
    /// The place's code, e.g. `HAL-B1`
    #[arg(long, value_name = "PLACE")]
    place: String,
    /// What kind of place it is; it lies in a place of a wider kind
    #[arg(long = "place-kind", value_name = "PLACE_KIND", value_parser = ["site", "building", "floor", "room", "zone"])]
    place_kind: String,
    /// Its name; empty = its code
    #[arg(long, value_name = "NAME", default_value = "")]
    name: String,
    /// The place it lies in; empty = none
    #[arg(long, value_name = "PARENT", default_value = "")]
    parent: String,
    /// Where it is on the map, `LATITUDE,LONGITUDE` in degrees; empty = where the place it lies in is
    #[arg(long, value_name = "COORDINATES", default_value = "", allow_hyphen_values = true)]
    coordinates: String,
    /// What it is called in the other registers, a comma list (`plnt:PH1,asim:HAL/R2`); empty = none
    #[arg(long, value_name = "ALIASES", default_value = "")]
    aliases: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct DeletePlaceArgs {
    /// The place's code
    #[arg(long, value_name = "PLACE")]
    place: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ListPlacesArgs {}

#[derive(clap::Args)]
struct DefineModelArgs {
    /// The manufacturer (its name or an alias)
    #[arg(long, value_name = "MANUFACTURER")]
    manufacturer: String,
    /// The model's name
    #[arg(long, value_name = "MODEL")]
    model: String,
    /// The manufacturer's part number; empty = none
    #[arg(long = "part-number", value_name = "PART_NUMBER", default_value = "")]
    part_number: String,
    /// A JSON or YAML file with the specifications (an object); empty = none
    #[arg(long, value_name = "SPECS", default_value = "", value_parser = path_or_empty)]
    specs: PathBuf,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ImportModelsArgs {
    /// NetBox device-type YAML files
    #[arg(long, value_name = "FILES", num_args = 1.., required = true)]
    files: Vec<PathBuf>,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ExportModelsArgs {
    /// The folder the device-type files are written below
    #[arg(long, value_name = "DIR")]
    dir: PathBuf,
    /// Only this manufacturer's models (its name or an alias); empty = all
    #[arg(long, value_name = "MANUFACTURER", default_value = "")]
    manufacturer: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ModelsArgs {
    /// Only this manufacturer's models (its name or an alias); empty = all
    #[arg(long, value_name = "MANUFACTURER", default_value = "")]
    manufacturer: String,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ImportAssetsArgs {
    /// The CSV file: a header row, then one asset per row
    #[arg(long, value_name = "FILE", value_parser = path_or_empty)]
    file: PathBuf,
    /// The class of a row without a `class` column value; empty = every row names its class
    #[arg(long, value_name = "CLASS", default_value = "")]
    class: String,
    /// The namespace of a bare register code (`PMP-01` → `asum:PMP-01`)
    #[arg(long, value_name = "NAMESPACE", default_value = "asum")]
    namespace: String,
    /// A JSON or YAML object renaming headers to the columns the import
    /// reads (`{"Location": "physical.place", "Notes": ""}`, empty = ignore
    /// the column); empty = the headers as they are
    #[arg(long, value_name = "MAP", default_value = "", value_parser = path_or_empty)]
    map: PathBuf,
    /// `true` = check every row against the register and write nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ImportCobieArgs {
    /// The COBie workbook (.xlsx): the sheets Facility and Component, and
    /// Contact, Floor, Space and Type where it has them
    #[arg(long, value_name = "FILE", value_parser = path_or_empty)]
    file: PathBuf,
    /// The class of a component whose type `--map` gives none; empty = the map names every one
    #[arg(long, value_name = "CLASS", default_value = "")]
    class: String,
    /// The namespace of the components' register codes (`cobie:<facility>/<component>`)
    #[arg(long, value_name = "NAMESPACE", default_value = "cobie")]
    namespace: String,
    /// A JSON or YAML object naming the class of a type by its name or its
    /// category (`{"Feed pump": "pump", "23-27 17: Pumps": "pump"}`); empty =
    /// `--class` for every component
    #[arg(long, value_name = "MAP", default_value = "", value_parser = path_or_empty)]
    map: PathBuf,
    /// `true` = check every row against the register and write nothing
    #[arg(long = "dry-run", value_name = "DRY_RUN", num_args = 0..=1, default_missing_value = "true",
          action = clap::ArgAction::Set, default_value_t = false)]
    dry_run: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
struct ExportAssetsArgs {
    /// `csv` (default) or `json`
    #[arg(long, value_name = "FORMAT", default_value = "csv", value_parser = ["csv", "json"])]
    format: String,
    /// Only assets of this class; empty = every class
    #[arg(long, value_name = "CLASS", default_value = "")]
    class: String,
    /// Only assets with this facet; empty = every asset
    #[arg(long, value_name = "FACET", default_value = "")]
    facet: String,
    /// A filter `FIELD OP VALUE` as `list --where` reads it; repeat it
    #[arg(long = "where", value_name = "WHERE")]
    filters: Vec<String>,
    /// The file written; empty = stdout
    #[arg(long = "output-file", value_name = "OUTPUT_FILE", default_value = "", value_parser = path_or_empty)]
    output_file: PathBuf,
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

fn by_id(s: &AsumStore, prefix: &str) -> Asset {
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

fn pick(s: &AsumStore, p: &Pick) -> Asset {
    let (id, code, serial) = (p.id.clone().unwrap_or_default(), p.code.clone().unwrap_or_default(), p.serial.clone().unwrap_or_default());
    let given = [&id, &code, &serial].iter().filter(|v| !v.trim().is_empty()).count();
    if given != 1 {
        fail(1103, &[]);
    }
    if !id.trim().is_empty() {
        return by_id(s, &id);
    }
    let (found, key) = if !code.trim().is_empty() {
        let (ns, c) = pair(&code, "namespace:code");
        (s.by_code(ns, c), code.clone())
    } else {
        let (mfr, sr) = pair(&serial, "manufacturer:serial");
        (s.by_serial(mfr, sr), serial.clone())
    };
    found.unwrap_or_else(|e| store_failed(e)).unwrap_or_else(|| fail(1101, &[("key", &key)]))
}

/// What `a` lacks of what its class expects (built-in or the estate's).
fn lacks_of(s: &AsumStore, a: &Asset) -> Option<Lacks> {
    s.lacks(a).unwrap_or_else(|e| asum_failed(e))
}

/// The summary row of an asset: `gaps` the facets its class expects and it
/// lacks (null for a class nobody defined), `missing_attributes` the
/// required attributes of its class it lacks.
fn row(a: &Asset, l: Option<&Lacks>) -> Value {
    json!({
        "id": a.id.to_hex(),
        "name": a.name,
        "class": a.class_code(),
        "facets": a.facet_kinds(),
        "gaps": l.map(|l| l.facets.clone()),
        "missing_attributes": l.map(|l| l.attributes.clone()).unwrap_or_default(),
        "unknown_model": l.map(|l| l.unknown_model.clone()).filter(|m| !m.is_empty()),
        "last_seen": last_sighting(a).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
    })
}

/// Every facet's evidence as rows: the facet, who wrote it, when, how
/// sure, and where it was read (`source`, empty when the writer did not
/// say).
fn evidence_rows(a: &Asset) -> Vec<Value> {
    let all = serde_json::to_value(&a.facets).unwrap_or_default();
    let mut out = Vec::new();
    for f in a.facet_kinds() {
        let ev = all.get(f.as_str()).and_then(|v| v.get("evidence")).and_then(Value::as_array).cloned().unwrap_or_default();
        for e in ev {
            out.push(json!({
                "facet": f.as_str(),
                "family": e.get("family").cloned().unwrap_or(Value::Null),
                "at": e.get("at").cloned().unwrap_or(Value::Null),
                "confidence": e.get("confidence").cloned().unwrap_or(Value::Null),
                "source": e.get("source").and_then(Value::as_str).unwrap_or(""),
            }));
        }
    }
    out
}

fn text_row(a: &Asset, l: Option<&Lacks>) -> String {
    let facets: Vec<&str> = a.facet_kinds().iter().map(|f| f.as_str()).collect();
    let mut gaps = match l {
        Some(g) if !g.facets.is_empty() => format!("  gaps {}", g.facets.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(",")),
        _ => String::new(),
    };
    if let Some(g) = l.filter(|g| !g.attributes.is_empty()) {
        gaps.push_str(&format!("  lacks {}", g.attributes.join(",")));
    }
    if let Some(g) = l.filter(|g| !g.unknown_model.is_empty()) {
        gaps.push_str(&format!("  unknown model {}", g.unknown_model));
    }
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
    deliver_after(s, &a.common);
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
    let class = s.class(&asset.class_code()).unwrap_or_else(|e| asum_failed(e));
    let lacks = lacks_of(&s, &asset);
    let attributes = s.attributes(&asset.id).unwrap_or_else(|e| asum_failed(e));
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
    let evidence = evidence_rows(&asset);
    let reviews: Vec<asum_stor::Review> = s
        .reviews(true)
        .unwrap_or_else(|e| store_failed(e))
        .into_iter()
        .filter(|r| r.asset == asset.id.to_hex())
        .collect();
    let mut text = text_row(&asset, lacks.as_ref());
    for e in &evidence {
        text.push_str(&format!(
            "\n  {:<12} {:<8} {:.2} {} {}",
            e["facet"].as_str().unwrap_or(""),
            e["family"].as_str().unwrap_or(""),
            e["confidence"].as_f64().unwrap_or(0.0),
            e["at"].as_str().unwrap_or("").get(..10).unwrap_or(""),
            e["source"].as_str().unwrap_or("")
        ));
    }
    for r in reviews.iter().filter(|r| r.state == "open") {
        text.push_str(&format!("\n  review {}.{}: {} kept, {} offered by {} ({})", r.facet, r.field, r.stored, r.discovered, r.family.join(","), r.source));
    }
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
            "gaps": lacks.as_ref().map(|l| l.facets.clone()),
            "missing_attributes": lacks.as_ref().map(|l| l.attributes.clone()).unwrap_or_default(),
            "unknown_model": lacks.as_ref().map(|l| l.unknown_model.clone()).filter(|m| !m.is_empty()),
            "model": s.asset_model(&asset).unwrap_or_else(|e| store_failed(e)).and_then(|(_, m)| m),
            "place": place_of(&s, &asset),
            "attributes": attributes,
            "evidence": evidence,
            "reviews": reviews,
            "asset": asset,
            "events": events,
        }),
        &text,
    );
}

/// A day (its end, UTC) or an RFC 3339 moment; empty = now.
fn moment(v: &str, flag: &str) -> chrono::DateTime<chrono::Utc> {
    let v = v.trim();
    if v.is_empty() {
        return chrono::Utc::now();
    }
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(v) {
        return t.with_timezone(&chrono::Utc);
    }
    match chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        Ok(d) => d.and_hms_milli_opt(23, 59, 59, 999).map(|t| t.and_utc()).unwrap_or_else(chrono::Utc::now),
        Err(_) => fail(1130, &[("flag", flag), ("value", v)]),
    }
}

fn list(a: ListArgs) {
    let want = if a.facet.trim().is_empty() { None } else { Some(facet_kind(&a.facet)) };
    let filters: Vec<asum_stor::query::Filter> = a
        .filters
        .iter()
        .filter(|f| !f.trim().is_empty())
        .map(|f| asum_stor::query::Filter::parse(f).unwrap_or_else(|why| fail(1131, &[("reason", &why)])))
        .collect();
    let at = if a.at.trim().is_empty() { None } else { Some(moment(&a.at, "--at")) };
    let s = a.common.open_read();
    let assets = s.query_at(&filters, at).unwrap_or_else(|e| store_failed(e));
    let places = s.places().unwrap_or_else(|e| store_failed(e));
    let there = (!a.place.trim().is_empty()).then(|| places.find(&a.place).unwrap_or_else(|| fail(1152, &[("place", a.place.trim())])));
    let at_place = |x: &Asset| {
        there.is_none_or(|t| x.facets.physical.as_ref().and_then(|f| places.find(&f.place)).is_some_and(|p| if a.below { places.within(p, &t.place) } else { p.place == t.place }))
    };
    let now = chrono::Utc::now();
    let rows: Vec<(&Asset, Option<Lacks>)> = assets
        .iter()
        .filter(|x| want.is_none_or(|f| x.has_facet(f)))
        .filter(|x| a.class.trim().is_empty() || x.class_code() == a.class.trim())
        .filter(|x| at_place(x))
        .filter(|x| a.stale == 0 || is_stale(x, now, a.stale))
        .map(|x| (x, lacks_of(&s, x)))
        .filter(|(_, l)| !a.gaps || l.as_ref().is_some_and(|g| !g.is_empty()))
        .collect();
    msg(1002, &[("count", &rows.len().to_string())]);
    a.common.report(
        &Value::Array(rows.iter().map(|(x, l)| row(x, l.as_ref())).collect()),
        &rows.iter().map(|(x, l)| text_row(x, l.as_ref())).collect::<Vec<_>>().join("\n"),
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
        values = asum_stor::merge_json(&j, &values, "", &mut Vec::new());
    }
    if values.as_object().is_none_or(|o| o.is_empty()) {
        fail(1109, &[]);
    }
    let s = a.common.open_for_write(&a.family);
    let asset = by_id(&s, &a.id);
    let asset = s
        .set_facet(&asset.id, kind, values, FacetEvidence::new(a.family.clone(), a.confidence))
        .unwrap_or_else(|e| asum_failed(e));
    deliver_after(s, &a.common);
    msg(1010, &[("facet", kind.as_str()), ("id", &asset.id.to_hex()), ("name", &asset.name), ("family", &a.family)]);
    a.common.report(&json!({ "id": asset.id.to_hex(), "facet": kind, "asset": asset }), &text_row(&asset, None));
}

fn classes(a: ClassesArgs) {
    let s = a.common.open_read();
    let all = s.all_classes().unwrap_or_else(|e| asum_failed(e));
    msg(1004, &[("count", &all.len().to_string())]);
    let text = all
        .iter()
        .map(|c| {
            let attrs = c.attributes.iter().map(|x| format!("{}:{}{}", x.name, x.kind, if x.required { ":required" } else { "" })).collect::<Vec<_>>();
            format!(
                "{:<18} {:<26} {:<8} {}{}",
                c.code,
                c.title,
                c.origin,
                c.expects.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(","),
                if attrs.is_empty() { String::new() } else { format!("  attributes {}", attrs.join(",")) }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    a.common.report(&serde_json::to_value(&all).unwrap_or_default(), &text);
}

/// A comma list of facet names (empty = none).
fn facet_list(v: &str) -> Vec<FacetKind> {
    v.split(',').map(str::trim).filter(|x| !x.is_empty()).map(facet_kind).collect()
}

fn define_class(a: DefineClassArgs) {
    let expects = facet_list(&a.expects);
    let attributes: Vec<Attribute> = a
        .attribute
        .iter()
        .map(|x| Attribute::parse(x).unwrap_or_else(|why| fail(1147, &[("reason", &why)])))
        .collect();
    let s = a.common.open_for_write("asum");
    let (c, existed) = s.define_class(&a.code, &a.title, expects, attributes).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1147, &[("reason", &why)]),
        e => asum_failed(e),
    });
    msg(1144, &[("code", &c.code), ("how", if existed { "redefined" } else { "defined" }), ("facets", &c.expects.len().to_string()), ("attributes", &c.attributes.len().to_string())]);
    a.common.report(&serde_json::to_value(&c).unwrap_or_default(), &format!("{} {}", c.code, if existed { "redefined" } else { "defined" }));
}

fn delete_class(a: DeleteClassArgs) {
    let s = a.common.open_for_write("asum");
    let gone = s.delete_class(a.code.trim()).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1121, &[("reason", &why)]),
        e => asum_failed(e),
    });
    if !gone {
        fail(1122, &[("code", a.code.trim())]);
    }
    msg(1145, &[("code", a.code.trim())]);
    a.common.report(&json!({ "code": a.code.trim(), "deleted": true }), &format!("{} deleted", a.code.trim()));
}

fn set_attributes(a: AttributesSetArgs) {
    let values = set_values(&a.set);
    let Some(map) = values.as_object().filter(|o| !o.is_empty()).cloned() else { fail(1109, &[]) };
    let s = a.common.open_for_write("asum");
    let asset = by_id(&s, &a.id);
    let all = s.set_attributes(&asset.id, &map).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1123, &[("reason", &why)]),
        e => asum_failed(e),
    });
    deliver_after(s, &a.common);
    msg(1146, &[("count", &map.len().to_string()), ("id", &asset.id.to_hex()), ("name", &asset.name)]);
    a.common.report(&json!({ "id": asset.id.to_hex(), "attributes": all }), &format!("{} {}", &asset.id.to_hex()[..12], all));
}

/// One rule as a row.
fn rule_row(r: &asum_stor::rules::Identify) -> Value {
    json!({ "name": r.name, "keys": r.keys, "class": r.class, "priority": r.priority })
}

fn rule_text(r: &asum_stor::rules::Identify) -> String {
    format!("{:>4}  {:<24} {:<28} {}", r.priority, r.name, r.keys.join(","), if r.class.is_empty() { "every class" } else { &r.class })
}

/// How many groups and assets a merge by `rules` would unite now.
fn would_unite(s: &AsumStore, rules: &asum_stor::rules::Rules) -> (usize, usize) {
    let g = s.merge_preview(rules).unwrap_or_else(|e| asum_failed(e));
    (g.len(), g.iter().map(|x| x.absorbed.len() + 1).sum())
}

fn define_rule(a: DefineRuleArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let mut rules = s.rules().unwrap_or_else(|e| asum_failed(e));
    let replaced = rules.identify.iter().any(|r| r.name.trim().eq_ignore_ascii_case(a.name.trim()));
    let keys: Vec<String> = a.keys.iter().map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()).collect();
    let rule = asum_stor::rules::Identify { name: a.name.trim().to_string(), keys, class: a.class.trim().to_lowercase(), priority: a.priority };
    rules.define(rule.clone()).unwrap_or_else(|reason| fail(1116, &[("reason", &reason)]));
    let (groups, assets) = would_unite(&s, &rules);
    if !a.dry_run {
        s.set_rules(&rules).unwrap_or_else(|e| asum_failed(e));
    }
    let what = if replaced { "replaced" } else { "defined" };
    let class = if rule.class.is_empty() { "every class".to_string() } else { rule.class.clone() };
    let params = [
        ("name", rule.name.as_str()),
        ("keys", &rule.keys.join(",")),
        ("class", class.as_str()),
        ("priority", &rule.priority.to_string()),
        ("what", what),
        ("groups", &groups.to_string()),
        ("assets", &assets.to_string()),
    ];
    msg(if a.dry_run { 1040 } else { 1041 }, &params);
    a.common.report(
        &json!({ "dry_run": a.dry_run, "rule": rule_row(&rule), "replaced": replaced, "would_unite": { "groups": groups, "assets": assets } }),
        &rule_text(&rule),
    );
}

fn delete_rule(a: DeleteRuleArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let mut rules = s.rules().unwrap_or_else(|e| asum_failed(e));
    if !rules.remove(&a.name) {
        fail(1120, &[("name", a.name.trim())]);
    }
    if !a.dry_run {
        s.set_rules(&rules).unwrap_or_else(|e| asum_failed(e));
    }
    let left = rules.identify.len().to_string();
    msg(if a.dry_run { 1043 } else { 1044 }, &[("name", a.name.trim()), ("left", &left)]);
    if rules.identify.is_empty() {
        msg(1045, &[]);
    }
    a.common.report(
        &json!({ "dry_run": a.dry_run, "deleted": a.name.trim(), "left": rules.ordered().iter().map(|r| rule_row(r)).collect::<Vec<_>>() }),
        &format!("{} deleted; {left} rule(s) left", a.name.trim()),
    );
}

fn list_rules(common: &Common) {
    let s = common.open_read();
    let rules = s.rules().unwrap_or_else(|e| asum_failed(e));
    let rows: Vec<Value> = rules.ordered().iter().map(|r| rule_row(r)).collect();
    let authorities: Vec<Value> = rules
        .precedence
        .iter()
        .map(|p| json!({ "field": p.field, "order": p.order, "authority": rules.authority(&p.field) }))
        .collect();
    msg(1042, &[("count", &rows.len().to_string()), ("authorities", &authorities.len().to_string())]);
    let mut text: Vec<String> = rules.ordered().iter().map(|r| rule_text(r)).collect();
    if !rules.ignore.is_empty() {
        text.push(format!("ignored values: {}", rules.ignore.join(", ")));
    }
    for p in &rules.precedence {
        text.push(format!("authority {}: {}", p.field, p.order.join(" > ")));
    }
    common.report(&json!({ "rules": rows, "ignore": rules.ignore, "authorities": authorities }), &text.join("\n"));
}

fn set_authority(a: AuthorityArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let mut rules = s.rules().unwrap_or_else(|e| asum_failed(e));
    let fields = rules.set_authority(&a.facet, &a.source).unwrap_or_else(|reason| fail(1116, &[("reason", &reason)]));
    // the open reviews the rules then decide (at the next reconcile)
    let decides = s
        .reviews(false)
        .unwrap_or_else(|e| store_failed(e))
        .iter()
        .filter(|r| rules.feeder_wins(&format!("{}.{}", r.facet, r.field), &r.family, &r.stored_by).is_some())
        .count();
    if !a.dry_run {
        s.set_rules(&rules).unwrap_or_else(|e| asum_failed(e));
    }
    let source = a.source.trim().to_lowercase();
    let f = fields.join(", ");
    if source == "none" {
        msg(if a.dry_run { 1046 } else { 1048 }, &[("fields", &f), ("source", "none"), ("decides", "0")]);
    } else {
        msg(if a.dry_run { 1046 } else { 1047 }, &[("fields", &f), ("source", &source), ("decides", &decides.to_string())]);
    }
    a.common.report(
        &json!({ "dry_run": a.dry_run, "fields": fields, "source": source, "decides_open_reviews": decides }),
        &format!("{f}: {source}"),
    );
}

fn reconcile(a: ReconcileArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let r = s.reconcile(a.dry_run).unwrap_or_else(|e| asum_failed(e));
    let n_assets: usize = r.groups.iter().map(|g| g.absorbed.len() + 1).sum();
    for g in &r.groups {
        for c in &g.conflicts {
            msg(1022, &[("serial", &g.serial), ("conflict", c)]);
        }
    }
    for d in &r.decided {
        msg(1052, &[
            ("field", &d.field),
            ("name", &d.name),
            ("kept", &d.kept.to_string()),
            ("kept_from", &d.kept_from),
            ("dropped", &d.dropped.to_string()),
            ("dropped_from", &d.dropped_from),
            ("how", &d.how),
        ]);
    }
    let (g, n, dc, open) = (r.groups.len().to_string(), n_assets.to_string(), r.decided.len().to_string(), r.open_reviews.to_string());
    if r.groups.is_empty() && r.decided.is_empty() {
        msg(1053, &[("open", &open)]);
    } else if a.dry_run {
        msg(1050, &[("groups", &g), ("assets", &n), ("decided", &dc), ("open", &open)]);
    } else {
        msg(1051, &[("groups", &g), ("assets", &n), ("decided", &dc), ("open", &open)]);
    }
    let mut text: Vec<String> = r
        .groups
        .iter()
        .map(|x| format!("{} [{}]  {} ({}) ← {}", x.serial, x.rule, &x.primary[..12], x.primary_name, x.absorbed.iter().map(|h| &h[..12]).collect::<Vec<_>>().join(", ")))
        .collect();
    text.extend(r.decided.iter().map(|d| format!("{} on {}: {} ({}) kept, {} ({}) dropped", d.field, d.name, d.kept, d.kept_from, d.dropped, d.dropped_from)));
    a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &text.join("\n"));
}

fn merge(a: MergeArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let groups = s.merge_by_rules(a.dry_run).unwrap_or_else(|e| asum_failed(e));
    if !a.dry_run {
        deliver_after(s, &a.common);
    }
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

fn split(a: SplitArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let asset = by_id(&s, &a.id);
    let r = s.split(&asset.id, &a.keys, !a.dry_run).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1124, &[("reason", &why)]),
        e => asum_failed(e),
    });
    if !a.dry_run {
        deliver_after(s, &a.common);
    }
    let keys = r.keys.join(", ");
    let how = if r.restored { "the merged asset back" } else { "a new asset" };
    msg(if a.dry_run { 1060 } else { 1061 }, &[("keys", &keys), ("from", &r.from), ("to", &r.to), ("how", how)]);
    a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &format!("{} → {} ({}): {}", &r.from[..12], &r.to[..12], how, keys));
}

/// The source of a migration under its name of today. A source may still be
/// named as its family was called when the register was written.
fn migrate_source(v: &str) -> Result<String, String> {
    const SOURCES: [&str; 2] = ["aspm", "asim"];
    let now = asum_stor::renamed_families::current(v);
    if SOURCES.contains(&now) {
        Ok(now.to_string())
    } else {
        Err(format!("one of: {}", SOURCES.join(", ")))
    }
}

fn migrate(a: MigrateArgs) {
    let s = if a.real { a.common.open_for_write("asum") } else { a.common.open_read() };
    // a store taken in by its path: across the organisations only
    tenants::ORGANISATIONS.across_only("migrate");
    let r = match a.from.as_str() {
        "aspm" => s.migrate_from_aspm(&a.source, a.real),
        _ => s.migrate_from_asim(&a.source, a.real),
    }
    .unwrap_or_else(|e| asum_failed(e));
    if a.real {
        deliver_after(s, &a.common);
    }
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
        ("would_update", n(r.would_update)),
        ("updated", n(r.updated)),
        ("already_present", n(r.already_present)),
        ("merged", n(r.merged.len())),
        ("conflicts", n(r.conflicts.len())),
    ];
    let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    msg(if a.real { 1031 } else { 1030 }, &params);
    let text = format!(
        "{} from {}: read {}, {} {}, {} {}, already present {}, merged {}, conflicts {}",
        if a.real { "migrated" } else { "dry run" },
        r.from,
        r.read,
        if a.real { "written" } else { "would write" },
        if a.real { r.written } else { r.would_write },
        if a.real { "updated" } else { "would update" },
        if a.real { r.updated } else { r.would_update },
        r.already_present,
        r.merged.len(),
        r.conflicts.len()
    );
    a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &text);
}

fn yaml_file(p: &std::path::Path) -> Value {
    let name = p.display().to_string();
    let t = std::fs::read_to_string(p).unwrap_or_else(|e| fail(9002, &[("path", &name), ("reason", &e.to_string())]));
    serde_yaml::from_str::<Value>(&t).unwrap_or_else(|e| fail(1136, &[("path", &name), ("reason", &e.to_string())]))
}

fn define_manufacturer(a: DefineManufacturerArgs) {
    let aliases: Vec<String> = a.aliases.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
    let s = a.common.open_for_write("asum");
    let m = s.define_manufacturer(&a.name, aliases).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1135, &[("reason", &why)]),
        e => asum_failed(e),
    });
    msg(1090, &[("name", &m.name), ("aliases", &m.aliases.join(", "))]);
    a.common.report(&serde_json::to_value(&m).unwrap_or_default(), &format!("{} ({})", m.name, m.aliases.join(", ")));
}

fn define_model(a: DefineModelArgs) {
    let specs = if a.specs.as_os_str().is_empty() { Value::Null } else { yaml_file(&a.specs) };
    let s = a.common.open_for_write("asum");
    let (m, existed) = s.define_model(&a.manufacturer, &a.model, &a.part_number, specs, "").unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1135, &[("reason", &why)]),
        e => asum_failed(e),
    });
    msg(1091, &[("manufacturer", &m.manufacturer), ("model", &m.model), ("how", if existed { "redefined" } else { "defined" })]);
    a.common.report(&serde_json::to_value(&m).unwrap_or_default(), &format!("{} {}", m.manufacturer, m.model));
}

/// A NetBox device-type file as (manufacturer, model, part number, specs).
fn netbox_type(p: &std::path::Path) -> (String, String, String, Value) {
    let name = p.display().to_string();
    let mut v = yaml_file(p);
    let Some(o) = v.as_object_mut() else { fail(1136, &[("path", &name), ("reason", "not a mapping")]) };
    let take = |o: &mut serde_json::Map<String, Value>, k: &str| o.remove(k).and_then(|x| x.as_str().map(str::to_string)).unwrap_or_default();
    let (maker, model, part) = (take(o, "manufacturer"), take(o, "model"), take(o, "part_number"));
    if maker.trim().is_empty() || model.trim().is_empty() {
        fail(1136, &[("path", &name), ("reason", "a device type names its manufacturer and its model")]);
    }
    (maker, model, part, v)
}

fn import_models(a: ImportModelsArgs) {
    let types: Vec<(String, (String, String, String, Value))> = a.files.iter().map(|f| (f.display().to_string(), netbox_type(f))).collect();
    let s = a.common.open_for_write("asum");
    // rows and mark in one transaction: a repeated start of the step does not
    // write over a definition somebody has changed since
    let work = fndn_prim::once::Work::here("asum import models");
    let ((rows, new, again), already) = s
        .once(work.as_ref(), |v| {
            let (mut rows, mut new, mut again) = (Vec::new(), 0usize, 0usize);
            for (file, (maker, model, part, specs)) in &types {
                let (m, existed) = v.define_model(maker, model, part, specs.clone(), file)?;
                if existed { again += 1 } else { new += 1 }
                rows.push(m);
            }
            Ok((rows, new, again))
        })
        .unwrap_or_else(|e| match e {
            AsumError::Refused(why) => fail(1135, &[("reason", &why)]),
            e => asum_failed(e),
        });
    if already {
        eprintln!("{}", fndn_prim::once::ALREADY);
    }
    msg(1092, &[("files", &a.files.len().to_string()), ("new", &new.to_string()), ("again", &again.to_string())]);
    let text = rows.iter().map(|m| format!("{:<28} {:<32} {}", m.manufacturer, m.model, m.part_number)).collect::<Vec<_>>().join("\n");
    a.common.report(&serde_json::to_value(&rows).unwrap_or_default(), &text);
}

fn define_place(a: DefinePlaceArgs) {
    use asum_stor::places::{Coordinates, PlaceKind};
    let kind = PlaceKind::parse(&a.place_kind).unwrap_or(PlaceKind::Site);
    let coordinates = match a.coordinates.trim() {
        "" => None,
        c => Some(Coordinates::parse(c).unwrap_or_else(|why| fail(1153, &[("reason", &why)]))),
    };
    let aliases = a.aliases.split(',').map(str::to_string).collect();
    let s = a.common.open_for_write("asum");
    let (p, existed) = s.define_place(&a.place, &a.name, kind, &a.parent, coordinates, aliases).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1153, &[("reason", &why)]),
        e => asum_failed(e),
    });
    msg(1148, &[("kind", p.kind.as_str()), ("place", &p.place), ("how", if existed { "redefined" } else { "defined" }), ("parent", if p.parent.is_empty() { "—" } else { &p.parent })]);
    a.common.report(&serde_json::to_value(&p).unwrap_or_default(), &format!("{} {} ({})", p.place, p.name, p.kind.as_str()));
}

fn delete_place(a: DeletePlaceArgs) {
    let s = a.common.open_for_write("asum");
    let p = s.delete_place(&a.place).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1153, &[("reason", &why)]),
        e => asum_failed(e),
    });
    let Some(p) = p else { fail(1152, &[("place", a.place.trim())]) };
    msg(1149, &[("place", &p.place)]);
    a.common.report(&json!({ "deleted": p.place }), &format!("{} deleted", p.place));
}

fn list_places(common: &Common) {
    let s = common.open_read();
    let places = s.places().unwrap_or_else(|e| store_failed(e));
    let assets = s.all_assets().unwrap_or_else(|e| store_failed(e));
    let rows = places.tree(&assets);
    let located: usize = rows.iter().map(|r| r.assets).sum();
    let elsewhere = assets.iter().filter(|a| a.facets.physical.as_ref().is_some_and(|f| !f.place.trim().is_empty())).count().saturating_sub(located);
    msg(1150, &[("count", &rows.len().to_string()), ("assets", &located.to_string()), ("elsewhere", &elsewhere.to_string())]);
    let text = rows
        .iter()
        .map(|r| {
            let code = format!("{}{}", "  ".repeat(r.depth), r.place.place);
            let geo = r.place.coordinates.map_or(String::new(), |c| format!("  {},{}", c.latitude, c.longitude));
            let aliases = if r.place.aliases.is_empty() { String::new() } else { format!("  ({})", r.place.aliases.join(", ")) };
            format!("{code:<28} {:<9} {:<28} {:>6} {:>6}{geo}{aliases}", r.place.kind.as_str(), r.place.name, r.assets, r.assets_below)
        })
        .collect::<Vec<_>>()
        .join("\n");
    common.report(&serde_json::to_value(&rows).unwrap_or_default(), &text);
}

/// The place an asset is at, from the site down, for `show`; `null` where
/// its value names no place.
fn place_of(s: &AsumStore, a: &Asset) -> Value {
    let places = s.places().unwrap_or_else(|e| store_failed(e));
    let Some(p) = a.facets.physical.as_ref().and_then(|f| places.find(&f.place)) else { return Value::Null };
    json!({
        "place": p.place,
        "path": places.path(p).iter().map(|x| json!({ "place": x.place, "kind": x.kind, "name": x.name })).collect::<Vec<_>>(),
        "coordinates": places.coordinates(p),
    })
}

fn models(a: ModelsArgs) {
    let s = a.common.open_read();
    let makers = s.manufacturers().unwrap_or_else(|e| store_failed(e));
    let want = if a.manufacturer.trim().is_empty() { None } else { Some(s.manufacturer_name(&a.manufacturer).unwrap_or_else(|e| store_failed(e))) };
    let models: Vec<asum_stor::models::Model> = s
        .models()
        .unwrap_or_else(|e| store_failed(e))
        .into_iter()
        .filter(|m| want.as_ref().is_none_or(|w| &m.manufacturer == w))
        .collect();
    msg(1093, &[("manufacturers", &makers.len().to_string()), ("models", &models.len().to_string())]);
    let text = models.iter().map(|m| format!("{:<28} {:<32} {}", m.manufacturer, m.model, m.part_number)).collect::<Vec<_>>().join("\n");
    a.common.report(&json!({ "manufacturers": makers, "models": models }), &text);
}

fn export_models(a: ExportModelsArgs) {
    let s = a.common.open_read();
    let want = if a.manufacturer.trim().is_empty() { None } else { Some(s.manufacturer_name(&a.manufacturer).unwrap_or_else(|e| store_failed(e))) };
    let models: Vec<asum_stor::models::Model> =
        s.models().unwrap_or_else(|e| store_failed(e)).into_iter().filter(|m| want.as_ref().is_none_or(|w| &m.manufacturer == w)).collect();
    let mut files = Vec::new();
    for m in &models {
        let (rel, v) = m.device_type();
        let to = a.dir.join(&rel);
        let name = to.display().to_string();
        let body = serde_yaml::to_string(&v).unwrap_or_else(|e| fail(1134, &[("path", &name), ("reason", &e.to_string())]));
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(1134, &[("path", &dir.display().to_string()), ("reason", &e.to_string())]));
        }
        std::fs::write(&to, body).unwrap_or_else(|e| fail(1134, &[("path", &name), ("reason", &e.to_string())]));
        files.push(json!({ "manufacturer": m.manufacturer, "model": m.model, "file": name }));
    }
    msg(1088, &[("count", &files.len().to_string()), ("dir", &a.dir.display().to_string())]);
    let text = files.iter().map(|f| f["file"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>().join("\n");
    a.common.report(&Value::Array(files), &text);
}

/// A `--map` file: a JSON or YAML object of texts; no file = an empty one.
fn read_map(file: &Path) -> std::collections::BTreeMap<String, String> {
    if file.as_os_str().is_empty() {
        return Default::default();
    }
    let m = file.display().to_string();
    let t = std::fs::read_to_string(file).unwrap_or_else(|e| fail(9002, &[("path", &m), ("reason", &e.to_string())]));
    serde_yaml::from_str(&t).unwrap_or_else(|e| fail(1132, &[("path", &m), ("reason", &e.to_string())]))
}

/// The sheets of a COBie workbook; a sheet it may lack is left out.
fn cobie_sheets(file: &Path) -> Result<asum_stor::cobie::Workbook, String> {
    let mut book = asum_stor::cobie::Workbook::new();
    for (name, needed) in asum_stor::cobie::SHEETS {
        let t = match usrl_lib::sheet::read_table(file, name) {
            Ok(t) => t,
            Err(e) if !needed && e.contains(&format!("no sheet '{name}'")) => continue,
            Err(e) => return Err(e),
        };
        let mut rows = Vec::new();
        for r in &t.rows {
            let mut cells = std::collections::BTreeMap::new();
            for (i, h) in t.head.iter().enumerate().filter(|(_, h)| !h.trim().is_empty()) {
                cells.insert(h.trim().to_string(), t.cell(r, Some(i))?);
            }
            rows.push(asum_stor::cobie::SheetRow { row: r.line, cells });
        }
        book.insert(name.to_string(), rows);
    }
    Ok(book)
}

fn import_cobie(a: ImportCobieArgs) {
    let p = a.file.display().to_string();
    let book = cobie_sheets(&a.file).unwrap_or_else(|e| fail(1158, &[("reason", &e)]));
    let map = read_map(&a.map);
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let r = s.import_cobie(&book, &p, a.class.trim(), a.namespace.trim(), &map, !a.dry_run).unwrap_or_else(|e| asum_failed(e));
    let n = |v: usize| v.to_string();
    if !r.refused.is_empty() {
        for x in &r.refused {
            msg(1156, &[("sheet", &x.sheet), ("row", &n(x.row)), ("reason", &x.reason)]);
        }
        a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &format!("refused: {} row(s)", r.refused.len()));
        fail(1157, &[("file", &p), ("refused", &n(r.refused.len()))]);
    }
    if !a.dry_run {
        deliver_after(s, &a.common);
    }
    msg(
        if a.dry_run { 1154 } else { 1155 },
        &[("file", &p), ("facility", &r.facility), ("places", &n(r.places)), ("models", &n(r.models)), ("created", &n(r.created)), ("updated", &n(r.updated))],
    );
    let text = r.assets.iter().map(|x| format!("{:>4} {:<8} {} {}", x.row, x.outcome, x.id.get(..12).unwrap_or(""), x.key)).collect::<Vec<_>>().join("\n");
    a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &text);
}

fn import_assets(a: ImportAssetsArgs) {
    let p = a.file.display().to_string();
    let text = std::fs::read_to_string(&a.file).unwrap_or_else(|e| fail(9002, &[("path", &p), ("reason", &e.to_string())]));
    let map = read_map(&a.map);
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let r = s.import_csv(&text, &p, a.class.trim(), a.namespace.trim(), &map, !a.dry_run).unwrap_or_else(|e| asum_failed(e));
    let n = |v: usize| v.to_string();
    for x in r.results.iter().filter(|x| x.outcome == "refused") {
        msg(1086, &[("row", &n(x.row)), ("reason", &x.reason)]);
    }
    if r.refused > 0 {
        a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &format!("refused: {} of {} row(s)", r.refused, r.rows));
        fail(1133, &[("file", &p), ("refused", &n(r.refused)), ("rows", &n(r.rows))]);
    }
    if !a.dry_run {
        deliver_after(s, &a.common);
    }
    msg(if a.dry_run { 1084 } else { 1085 }, &[("file", &p), ("rows", &n(r.rows)), ("created", &n(r.created)), ("updated", &n(r.updated))]);
    let text = r.results.iter().map(|x| format!("{:>4} {:<8} {} {}", x.row, x.outcome, x.id.get(..12).unwrap_or(""), x.key)).collect::<Vec<_>>().join("\n");
    a.common.report(&serde_json::to_value(&r).unwrap_or_default(), &text);
}

fn export_assets(a: ExportAssetsArgs) {
    let want = if a.facet.trim().is_empty() { None } else { Some(facet_kind(&a.facet)) };
    let filters: Vec<asum_stor::query::Filter> = a
        .filters
        .iter()
        .filter(|f| !f.trim().is_empty())
        .map(|f| asum_stor::query::Filter::parse(f).unwrap_or_else(|why| fail(1131, &[("reason", &why)])))
        .collect();
    let s = a.common.open_read();
    let assets: Vec<Asset> = s
        .query_at(&filters, None)
        .unwrap_or_else(|e| store_failed(e))
        .into_iter()
        .filter(|x| want.is_none_or(|f| x.has_facet(f)))
        .filter(|x| a.class.trim().is_empty() || x.class_code() == a.class.trim())
        .collect();
    let body = if a.format == "json" {
        let rows: Vec<Value> = assets
            .iter()
            .map(|x| json!({ "asset": x, "attributes": s.attributes(&x.id).unwrap_or_else(|e| asum_failed(e)) }))
            .collect();
        serde_json::to_string_pretty(&rows).unwrap_or_default() + "\n"
    } else {
        s.export_csv(&assets).unwrap_or_else(|e| asum_failed(e))
    };
    let to = a.output_file.display().to_string();
    if to.is_empty() {
        print!("{body}");
    } else {
        std::fs::write(&a.output_file, &body).unwrap_or_else(|e| fail(1134, &[("path", &to), ("reason", &e.to_string())]));
    }
    msg(1087, &[("count", &assets.len().to_string()), ("format", &a.format), ("to", if to.is_empty() { "stdout" } else { &to })]);
}

fn diff(a: DiffArgs) {
    let (from, to) = (moment(&a.from, "--from"), moment(&a.to, "--to"));
    if from > to {
        fail(1130, &[("flag", "--from"), ("value", "a day after --to")]);
    }
    let s = a.common.open_read();
    let d = s.register_diff(from, to).unwrap_or_else(|e| store_failed(e));
    let n = |v: usize| v.to_string();
    msg(1080, &[("from", &from.to_rfc3339()), ("to", &to.to_rfc3339()), ("added", &n(d.added.len())), ("removed", &n(d.removed.len())), ("changed", &n(d.changed.len()))]);
    let mut text = Vec::new();
    for (sign, rows) in [("+", &d.added), ("-", &d.removed), ("~", &d.changed)] {
        for r in rows.iter() {
            text.push(format!("{sign} {}  {:<28} {:<18} {}", &r.id[..12], r.name, r.class, r.fields.join(",")));
        }
    }
    a.common.report(&serde_json::to_value(&d).unwrap_or_default(), &text.join("\n"));
}

fn stats(a: StatsArgs) {
    let s = a.common.open_read();
    let st = s.stats().unwrap_or_else(|e| store_failed(e));
    let events = s.event_count().unwrap_or_else(|e| store_failed(e));
    let gaps = s.gaps().unwrap_or_else(|e| asum_failed(e)).len();
    let assets = s.all_assets().unwrap_or_else(|e| store_failed(e));
    let mut by_class = std::collections::BTreeMap::<String, usize>::new();
    let mut by_facet = std::collections::BTreeMap::<String, usize>::new();
    for x in &assets {
        *by_class.entry(x.class_code()).or_default() += 1;
        for f in x.facet_kinds() {
            *by_facet.entry(f.as_str().to_string()).or_default() += 1;
        }
    }
    let take_ins = s.take_ins().unwrap_or_else(|e| asum_failed(e));
    let now = chrono::Utc::now();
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
    for t in &take_ins {
        let age = (now - t.at).num_seconds().max(0);
        text.push_str(&format!("\nlast take-in from {}: {} ({} s ago), {} read, {} written, {} updated", t.from, t.at.to_rfc3339(), age, t.read, t.written, t.updated));
        msg(1094, &[("from", &t.from), ("at", &t.at.to_rfc3339()), ("age", &age.to_string())]);
    }
    let take_ins: Vec<Value> = take_ins
        .iter()
        .map(|t| {
            let mut v = serde_json::to_value(t).unwrap_or_default();
            v["age_seconds"] = json!((now - t.at).num_seconds().max(0));
            v
        })
        .collect();
    a.common.report(
        &json!({
            "assets": st.asset_count,
            "relationships": st.relationship_count,
            "identity_aliases": st.identity_alias_count,
            "events": events,
            "gaps": gaps,
            "by_class": by_class,
            "by_facet": by_facet,
            "take_ins": take_ins,
        }),
        &text,
    );
}

fn verify_asset(a: VerifyAssetArgs) {
    let s = a.common.open_read();
    let ids: Vec<ifas_entity::AssetId> = match (&a.id, a.all) {
        (Some(id), _) if !id.trim().is_empty() => vec![by_id(&s, id).id],
        (_, Some(true)) => s.logged_ids().unwrap_or_else(|e| store_failed(e)),
        _ => fail(1117, &[]),
    };
    let verdicts: Vec<asum_stor::Verdict> =
        ids.iter().map(|id| s.verify_asset(id).unwrap_or_else(|e| store_failed(e))).collect();
    let count = |st: &str| verdicts.iter().filter(|v| v.state == st).count().to_string();
    for v in verdicts.iter().filter(|v| v.state == "drift") {
        msg(1141, &[("id", &v.id), ("name", &v.name), ("reason", &v.reason)]);
    }
    let (agree, drift, unrecorded) = (count("agrees"), count("drift"), count("unrecorded"));
    msg(1140, &[("checked", &verdicts.len().to_string()), ("agree", &agree), ("drift", &drift), ("unrecorded", &unrecorded)]);
    let text = verdicts
        .iter()
        .map(|v| format!("{}  {:<10} {:<28} {}", &v.id[..12], v.state, v.name, v.reason))
        .collect::<Vec<_>>()
        .join("\n");
    a.common.report(&json!({ "checked": verdicts.len(), "agree": verdicts.iter().filter(|v| v.state == "agrees").count(),
        "drift": verdicts.iter().filter(|v| v.state == "drift").count(), "assets": verdicts }), &text);
    if drift != "0" {
        std::process::exit(1);
    }
}

// ── REGISTER EVENTS OUT ────────────────────────────────────────────────

/// Send one queued event to its target.
fn send_one(o: &asum_stor::subscriptions::Outgoing) -> Result<(), String> {
    let body = o.body().to_string();
    let to = o.to.trim();
    if let Some(path) = to.strip_prefix("file:") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| e.to_string())?;
        return writeln!(f, "{body}").map_err(|e| e.to_string());
    }
    if let Some(cmd) = to.strip_prefix("wfen:") {
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let Some((family, rest)) = words.split_first() else { return Err("a wfen: target names no command".into()) };
        // the family's binary by the fleet's one search order (P6 fndn_prim::call)
        return match fndn_prim::call::Call::family_named(family).args(rest.iter().copied()).env("ASUM_EVENT", &body).run() {
            fndn_prim::call::Outcome::Exited(e) if e.success() => Ok(()),
            fndn_prim::call::Outcome::Exited(e) => Err(format!("aoex {cmd} ended with {}", e.status)),
            fndn_prim::call::Outcome::Absent(why) | fndn_prim::call::Outcome::Failed(why) => Err(format!("aoex {cmd}: {why}")),
            fndn_prim::call::Outcome::TimedOut { after, .. } => Err(format!("aoex {cmd} did not end within {after:?}")),
        };
    }
    let mut req = fndn_http::Request::post(to).map_err(|e| e.to_string())?.json_text(body).timeout(std::time::Duration::from_secs(10));
    if !o.secret_env.is_empty() {
        let key = std::env::var(&o.secret_env).map_err(|_| format!("the signing key ${} is not set", o.secret_env))?;
        req = req.auth(fndn_http::Auth::hmac_body("X-AO-Signature", key.into_bytes(), Some("X-AO-Timestamp")));
    }
    let r = fndn_http::Http::blocking().send(req).map_err(|e| e.to_string())?;
    if r.is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", r.status))
    }
}

/// Deliver the outbox: (delivered, failed, given up). The register is
/// CLOSED while an event is sent: the command a `wfen:` target starts may
/// read it, and a slow receiver holds nobody up. After a failure the rest of
/// that subscription waits for the next time. `all`: also what waits or was
/// given up (`deliver events`).
///
/// A register that cannot be opened again ends the delivery and not the
/// command, whose change is done: the event stays, and is sent again when
/// its hold is over.
fn deliver(s: AsumStore, c: &Common, all: bool) -> (usize, usize, usize) {
    let mut leave = std::collections::BTreeSet::new();
    let (mut ok, mut bad, mut dead) = (0, 0, 0);
    let path = c.path();
    let mut open = Some(s);
    while let Some(s) = open.take().or_else(|| AsumStore::open(&path).ok()) {
        let Some(o) = s.take_event(&leave, all, chrono::Utc::now()).unwrap_or_else(|e| asum_failed(e)) else {
            dead = s.outbox().unwrap_or_else(|e| store_failed(e)).iter().filter(|o| o.given_up()).count();
            break;
        };
        drop(s);
        let sent = send_one(&o);
        if let Err(why) = &sent {
            msg(1071, &[("what", &o.event.what), ("asset", &o.asset), ("to", &o.subscription), ("reason", why)]);
            leave.insert(o.subscription.clone());
            bad += 1;
        } else {
            ok += 1;
        }
        let Ok(s) = AsumStore::open(&path) else { break };
        match sent {
            Ok(()) => s.delivered(&o.key),
            Err(why) => s.undelivered(&o.key, &why),
        }
        .unwrap_or_else(|e| store_failed(e));
        open = Some(s);
    }
    (ok, bad, dead)
}

/// After a changing command's commit, as its last act on the register:
/// deliver what it queued (a failure stays queued and never fails the
/// command).
fn deliver_after(s: AsumStore, c: &Common) {
    if s.outbox().map(|o| !o.is_empty()).unwrap_or(false) {
        let (ok, bad, dead) = deliver(s, c, false);
        if ok + bad > 0 {
            msg(1070, &[("delivered", &ok.to_string()), ("failed", &bad.to_string()), ("given_up", &dead.to_string())]);
        }
    }
}

fn define_subscription(a: DefineSubscriptionArgs) {
    let on: Vec<String> = a.on.split(',').map(|w| w.trim().to_string()).collect();
    let s = a.common.open_for_write("asum");
    let (sub, existed) = s.define_subscription(&a.name, on, &a.to, &a.secret_env).unwrap_or_else(|e| match e {
        AsumError::Refused(why) => fail(1127, &[("reason", &why)]),
        e => asum_failed(e),
    });
    msg(1072, &[("name", &sub.name), ("how", if existed { "redefined" } else { "defined" }), ("on", &sub.on.join(",")), ("to", &sub.to)]);
    a.common.report(&serde_json::to_value(&sub).unwrap_or_default(), &format!("{} {} → {}", sub.name, sub.on.join(","), sub.to));
}

fn delete_subscription(a: DeleteSubscriptionArgs) {
    let s = a.common.open_for_write("asum");
    if !s.delete_subscription(a.name.trim()).unwrap_or_else(|e| asum_failed(e)) {
        fail(1128, &[("name", a.name.trim())]);
    }
    msg(1073, &[("name", a.name.trim())]);
    a.common.report(&json!({ "name": a.name.trim(), "deleted": true }), &format!("{} deleted", a.name.trim()));
}

fn subscriptions(a: SubscriptionsArgs) {
    let s = a.common.open_read();
    let subs = s.subscriptions().unwrap_or_else(|e| store_failed(e));
    let out = s.outbox().unwrap_or_else(|e| store_failed(e));
    let rows: Vec<Value> = subs
        .iter()
        .map(|x| {
            let q: Vec<&asum_stor::subscriptions::Outgoing> = out.iter().filter(|o| o.subscription == x.name).collect();
            json!({
                "name": x.name, "on": x.on, "to": x.to, "secret_env": x.secret_env, "defined_by": x.defined_by, "defined_at": x.defined_at,
                "queued": q.len(), "failing": q.iter().filter(|o| o.attempts > 0).count(),
                "last_error": q.iter().rev().find(|o| !o.last_error.is_empty()).map(|o| o.last_error.clone()),
            })
        })
        .collect();
    msg(1074, &[("count", &rows.len().to_string()), ("queued", &out.len().to_string())]);
    let text = rows
        .iter()
        .map(|r| format!("{:<20} {:<32} {}  queued {}", r["name"].as_str().unwrap_or(""), r["on"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(",")).unwrap_or_default(), r["to"].as_str().unwrap_or(""), r["queued"]))
        .collect::<Vec<_>>()
        .join("\n");
    a.common.report(&Value::Array(rows), &text);
}

fn deliver_events(a: DeliverEventsArgs) {
    let s = if a.dry_run { a.common.open_read() } else { a.common.open_for_write("asum") };
    let (ok, bad, dead) = if a.dry_run {
        let out = s.outbox().unwrap_or_else(|e| store_failed(e));
        (out.len(), 0, out.iter().filter(|o| o.given_up()).count())
    } else {
        deliver(s, &a.common, true)
    };
    msg(if a.dry_run { 1075 } else { 1070 }, &[("delivered", &ok.to_string()), ("failed", &bad.to_string()), ("given_up", &dead.to_string())]);
    a.common.report(&json!({ "dry_run": a.dry_run, "delivered": ok, "failed": bad, "given_up": dead }), &format!("delivered {ok}, failed {bad}, given up {dead}"));
    if bad > 0 {
        std::process::exit(1);
    }
}

fn verify_history(a: VerifyHistoryArgs) {
    let s = a.common.open_read();
    let ids: Vec<ifas_entity::AssetId> = match (&a.id, a.all) {
        (Some(id), _) if !id.trim().is_empty() => {
            // an asset merged away or retired is named by the log, not the store
            let p = id.trim().to_ascii_lowercase();
            let all = s.logged_ids().unwrap_or_else(|e| store_failed(e));
            let found: Vec<_> = all.into_iter().filter(|x| x.to_hex().starts_with(&p)).collect();
            match found.len() {
                1 => found,
                0 => fail(1101, &[("key", id)]),
                n => fail(1102, &[("prefix", id), ("count", &n.to_string())]),
            }
        }
        (_, Some(true)) => s.logged_ids().unwrap_or_else(|e| store_failed(e)),
        _ => fail(1117, &[]),
    };
    let logs: Vec<asum_stor::Sealed> = ids.iter().map(|id| s.verify_history(id).unwrap_or_else(|e| store_failed(e))).collect();
    let n = |st: &str| logs.iter().filter(|l| l.state == st).count();
    for l in logs.iter().filter(|l| l.state == "broken") {
        msg(1143, &[("id", &l.id), ("reason", &l.broken.join("; "))]);
    }
    msg(1142, &[("checked", &logs.len().to_string()), ("intact", &n("intact").to_string()), ("broken", &n("broken").to_string()), ("unsealed", &n("unsealed").to_string())]);
    let text = logs.iter().map(|l| format!("{}  {:<9} {} event(s), {} sealed  {}", &l.id[..12], l.state, l.events, l.sealed, l.broken.join("; "))).collect::<Vec<_>>().join("\n");
    a.common.report(&json!({ "checked": logs.len(), "intact": n("intact"), "broken": n("broken"), "unsealed": n("unsealed"), "logs": logs }), &text);
    if n("broken") > 0 {
        std::process::exit(1);
    }
}

// ── THE GENERATORS ─────────────────────────────────────────────────────

fn gen_man(a: GenManArgs) {
    std::fs::create_dir_all(&a.out).unwrap_or_else(|e| {
        eprintln!("aoex-asum: create {}: {e}", a.out.display());
        std::process::exit(1)
    });
    let mut n = 0usize;
    render_man(&command_spec::clap_bridge::with_policy(Cli::command(), "asum"), &a.out, None, &mut n);
    println!("wrote {n} man page(s) to {}", a.out.display());
}

/// One page per command, named `aoex-asum-<verb>.1` — the fleet's shape.
fn render_man(cmd: &clap::Command, out: &std::path::Path, prefix: Option<&str>, count: &mut usize) {
    let stem = match prefix {
        Some(p) => format!("{p}-{}", cmd.get_name()),
        None => cmd.get_name().to_string(),
    };
    let mut buf = Vec::new();
    if clap_mangen::Man::new(cmd.clone()).render(&mut buf).is_err() {
        eprintln!("aoex-asum: render {stem}");
        std::process::exit(1)
    }
    if let Err(e) = std::fs::write(out.join(format!("{stem}.1")), buf) {
        eprintln!("aoex-asum: write {stem}.1: {e}");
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

/// The commands whose effect is wrapped (`fndn_prim::once`): a repeated start
/// of a workflow step finds its own mark.
const RECOGNISE_THEMSELVES: &[(&str, &str)] = &[("import models", "recognises-itself")];

fn gen_specs_cli(a: GenSpecsCliArgs) {
    let spec = command_spec::clap_bridge::dump(&Cli::command(), "asum", "aoex-asum", true);
    let yaml = serde_yaml::to_string(&spec).unwrap_or_else(|e| {
        eprintln!("aoex-asum: gen-specs-cli: {e}");
        std::process::exit(1)
    });
    // `set` has subcommands: stamped `compiled: true` (the structural
    // default) so the surface codegen knows its kind
    let yaml = command_spec::stamp_kind_markers(&yaml, &[], &[]);
    let yaml = command_spec::stamp_after_loss(&yaml, RECOGNISE_THEMSELVES);
    if let Some(d) = a.out.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&a.out, yaml).unwrap_or_else(|e| {
        eprintln!("aoex-asum: write {}: {e}", a.out.display());
        std::process::exit(1)
    });
    println!("wrote {}", a.out.display());
}

/// THE READS whose verb is no read (the dry-run registry's `class: read`
/// records of asum, ao-ao specs/catalogs/dry-run.yaml): under the dry
/// run's latch they run — never reported as not run.
const READS: &[&str] = &["classes", "verify asset", "verify history", "subscriptions", "export assets", "export models", "models"];

fn main() -> anyhow::Result<()> {
    // the release this binary was built from: `--version`, `info`, the GUI
    command_spec::release_main!();
    // the reads whose verb is no read run under the dry run's latch (READS)
    command_spec::dry_run::declare_reads(READS);
    // The bare workflow verbs go through the shared family router: a verb
    // with a card runs as its workflow (the engine, the GUI's command
    // window), `--yaml` prints the resolved workflow instead. `false` =
    // run the compiled implementation below.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if router().route(&argv)? {
        return Ok(());
    }
    let cli = command_spec::clap_bridge::parse_nested_help_from::<Cli, _, _>(argv);
    tenants::ORGANISATIONS.set_flag(&cli.tenant);
    match cli.cmd {
        Cmd::Ingest(a) => ingest(a),
        Cmd::Show(a) => show(a),
        Cmd::List(ListArgs { what: Some(ListCmd::IdentificationRule(_)), common, .. }) => list_rules(&common),
        Cmd::List(ListArgs { what: Some(ListCmd::Places(_)), common, .. }) => list_places(&common),
        Cmd::List(a) => list(a),
        Cmd::Set(SetCmd::Facet(a)) => facet_set(a),
        Cmd::Set(SetCmd::Authority(a)) => set_authority(a),
        Cmd::Define(DefineCmd::IdentificationRule(a)) => define_rule(a),
        Cmd::Delete(DeleteCmd::IdentificationRule(a)) => delete_rule(a),
        Cmd::Reconcile(a) => reconcile(a),
        Cmd::Classes(a) => classes(a),
        Cmd::Define(DefineCmd::Class(a)) => define_class(a),
        Cmd::Define(DefineCmd::Subscription(a)) => define_subscription(a),
        Cmd::Delete(DeleteCmd::Class(a)) => delete_class(a),
        Cmd::Delete(DeleteCmd::Subscription(a)) => delete_subscription(a),
        Cmd::Subscriptions(a) => subscriptions(a),
        Cmd::Deliver(DeliverCmd::Events(a)) => deliver_events(a),
        Cmd::Set(SetCmd::Attributes(a)) => set_attributes(a),
        Cmd::Merge(a) => merge(a),
        Cmd::Split(a) => split(a),
        Cmd::Migrate(a) => migrate(a),
        Cmd::Stats(a) => stats(a),
        Cmd::Diff(a) => diff(a),
        Cmd::Import(ImportCmd::Assets(a)) => import_assets(a),
        Cmd::Import(ImportCmd::Models(a)) => import_models(a),
        Cmd::Import(ImportCmd::Cobie(a)) => import_cobie(a),
        Cmd::Define(DefineCmd::Manufacturer(a)) => define_manufacturer(a),
        Cmd::Define(DefineCmd::Model(a)) => define_model(a),
        Cmd::Define(DefineCmd::Place(a)) => define_place(a),
        Cmd::Delete(DeleteCmd::Place(a)) => delete_place(a),
        Cmd::Models(a) => models(a),
        Cmd::Export(ExportCmd::Assets(a)) => export_assets(a),
        Cmd::Export(ExportCmd::Models(a)) => export_models(a),
        Cmd::Verify(VerifyCmd::Asset(a)) => verify_asset(a),
        Cmd::Verify(VerifyCmd::History(a)) => verify_history(a),
        Cmd::GenMan(a) => gen_man(a),
        Cmd::GenSpecsCli(a) => gen_specs_cli(a),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use asum_stor::facets::gaps_of;
    use ifas_entity::builtin_classes;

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
            assert!(ASUM_VERBS.contains(&s.as_str()), "subcommand {s} is not a routable verb");
        }
        for v in ASUM_VERBS {
            assert!(subs.iter().any(|s| s == v), "verb {v} has no subcommand");
        }
    }

    #[test]
    fn every_verb_carries_a_card() {
        let wf = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/run/wf");
        // a verb's card (base/), or the generated atomic cards of its objects (atomic/set.facet.yaml)
        for v in ASUM_VERBS {
            let own = wf.join("base").join(format!("{v}.yaml")).is_file();
            let objects = std::fs::read_dir(wf.join("atomic")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(&format!("{v}.")));
            assert!(own || objects, "verb {v} has no card in {}", wf.display());
        }
    }

    /// `set facet` is ONE compiled command: its card is the generated atomic
    /// one. A card of its own in base/ made it a composed command whose one
    /// step is the same call — the engine nested it without end (`aoex asum
    /// set facet` typed at a shell never returned).
    #[test]
    fn the_set_facet_card_is_the_generated_atomic_card() {
        let wf = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/run/wf");
        assert!(!wf.join("base/set.facet.yaml").exists(), "a set facet card in base/ makes the command call itself");
        let card = std::fs::read_to_string(wf.join("atomic/set.facet.yaml")).expect("the set facet card");
        assert!(card.contains("name: set facet") && card.contains("kind: atomic") && card.contains("aoex asum set facet "), "{card}");
        let facts = router().facts(&["set".to_string(), "facet".to_string()]);
        assert!(facts.contains("kind: compiled") && facts.contains("composable: false"), "{facts}");
    }

    /// The scenario fixtures are real fndn documents, and each asset's id
    /// is the one its primary identity gives.
    #[test]
    fn the_scenario_fixtures_are_asset_documents() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures");
        for f in ["web-01.json", "db-01.json", "ct-console.json"] {
            let a: Asset = serde_json::from_str(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap();
            assert_eq!(a.id, ifas_entity::AssetId::from_identity(&a.primary_identity), "{f}");
        }
        for f in ["rel-db-on-web.json", "rel-ghost.json"] {
            let _: Relationship = serde_json::from_str(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap();
        }
    }

    /// EVERY NON-MUST RUNS WITH ITS DEFAULT, AND THE HELP SAYS WHAT THE
    /// DEFAULT DOES: `set facet --json` defaults to empty — its help says
    /// what empty means (gate check-defaults reads the same words), and the
    /// spec and the man page carry them.
    #[test]
    fn set_facet_json_says_what_empty_means() {
        let cmd = Cli::command();
        let facet = cmd.find_subcommand("set").and_then(|s| s.find_subcommand("facet")).expect("set facet");
        let json = facet.get_arguments().find(|a| a.get_long() == Some("json")).expect("--json");
        assert!(!json.is_required_set(), "--json is no must");
        assert_eq!(json.get_default_values(), [""], "its default is empty");
        let help = json.get_long_help().or(json.get_help()).expect("help").to_string();
        let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(help.contains("empty = the `--set` values alone"), "{help}");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for rel in ["specs/run/cli/cli.yaml", "specs/run/wf/atomic/set.facet.yaml", "cli/man/aoex-asum-set-facet.1"] {
            let text = std::fs::read_to_string(root.join(rel)).unwrap().replace('\\', "");
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(text.contains("empty = the `--set`") || text.contains("empty = the --set"), "{rel} does not say what an empty --json does");
        }
    }

    #[test]
    fn set_values_build_one_object() {
        let v = set_values(&["serial=SN-1".into(), "meters.hours=120".into(), "mass_kg=12.5".into(), "".into()]);
        assert_eq!(v, json!({ "serial": "SN-1", "meters": { "hours": 120 }, "mass_kg": 12.5 }));
        let v = set_values(&["kinds=[\"images\"]".into(), "classification=health".into()]);
        assert_eq!(v, json!({ "kinds": ["images"], "classification": "health" }));
    }

    /// A store holding the three fixture assets and their relationship.
    fn fixture_store() -> AsumStore {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures");
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
        let assets: Vec<Asset> =
            ["web-01.json", "db-01.json", "ct-console.json"].iter().map(|f| serde_json::from_str(&read(f)).unwrap()).collect();
        let rel: Relationship = serde_json::from_str(&read("rel-db-on-web.json")).unwrap();
        let s = AsumStore::in_memory().unwrap();
        s.set_family("disc");
        s.ingest(assets, vec![rel]).unwrap();
        s
    }

    // tests: list
    #[test]
    fn list_takes_its_filters_and_a_row_names_id_class_facets_and_gaps() {
        let Cmd::List(a) = Cli::try_parse_from(["aoex-asum", "list", "--where", "physical.place=hall 2", "--where", "name~ct"]).unwrap().cmd else { panic!("not list") };
        assert_eq!(a.filters.len(), 2);
        let Cmd::List(a) = Cli::try_parse_from(["aoex-asum", "list"]).unwrap().cmd else { panic!("not list") };
        assert_eq!((a.facet.as_str(), a.class.as_str(), a.gaps, a.stale, a.common.output.as_str()), ("", "", false, 0, "json"));
        let Cmd::List(a) =
            Cli::try_parse_from(["aoex-asum", "list", "--facet", "compute", "--gaps", "true", "--output", "text"]).unwrap().cmd
        else {
            panic!("not list")
        };
        assert_eq!((a.facet.as_str(), a.gaps, a.common.output.as_str()), ("compute", true, "text"));
        assert!(Cli::try_parse_from(["aoex-asum", "list", "--output", "xml"]).is_err());
        let s = fixture_store();
        let assets = s.all_assets().unwrap();
        assert_eq!(assets.len(), 3);
        for x in &assets {
            let l = s.lacks(x).unwrap();
            let r = row(x, l.as_ref());
            assert_eq!(r["id"], json!(x.id.to_hex()));
            assert_eq!(r["class"], json!(x.class_code()));
            assert!(r["facets"].is_array());
            assert!(r["last_seen"].is_string(), "discovery saw it: {r}");
            let t = text_row(x, l.as_ref());
            assert!(t.starts_with(&x.id.to_hex()[..12]) && t.contains(&x.name), "{t}");
            // the text row says `gaps` exactly when the class expects a facet the asset lacks
            assert_eq!(t.contains("  gaps "), gaps_of(x).is_some_and(|g| !g.is_empty()), "{t}");
        }
    }

    // tests: show
    #[test]
    fn show_needs_exactly_one_key_and_finds_the_asset_by_id_prefix() {
        assert!(Cli::try_parse_from(["aoex-asum", "show"]).is_err(), "a key is a must");
        assert!(Cli::try_parse_from(["aoex-asum", "show", "--id", "ab", "--code", "aspm:X"]).is_err(), "one key only");
        let Cmd::Show(a) = Cli::try_parse_from(["aoex-asum", "show", "--serial", "siemens:CT-4711"]).unwrap().cmd else {
            panic!("not show")
        };
        assert_eq!(pair(a.pick.serial.as_deref().unwrap(), "manufacturer:serial"), ("siemens", "CT-4711"));
        let s = fixture_store();
        let first = s.all_assets().unwrap().remove(0);
        let found = by_id(&s, &first.id.to_hex()[..12]);
        assert_eq!(found.id, first.id);
        // an ingested asset's history starts with the event of its creation
        assert!(!s.history(&first.id).unwrap().is_empty());
    }

    #[test]
    fn show_lists_every_facets_evidence_with_its_source() {
        let mut a = fixture_store().all_assets().unwrap().remove(0);
        a.facets.physical = Some(ifas_entity::Physical {
            place: "rack WEB43".into(),
            evidence: vec![
                FacetEvidence::new("disc", 0.6).with_source("https://bmc/redfish/v1/Chassis/1U"),
                FacetEvidence::new("aspm", 1.0),
            ],
            ..Default::default()
        });
        let rows = evidence_rows(&a);
        let phys: Vec<&Value> = rows.iter().filter(|r| r["facet"] == "physical").collect();
        assert_eq!(phys.len(), 2, "{rows:?}");
        assert_eq!(phys[0]["source"], "https://bmc/redfish/v1/Chassis/1U");
        assert_eq!(phys[1]["source"], "", "a writer that said no source");
    }

    // tests: define identification-rule, delete identification-rule, list identification-rule
    #[test]
    fn identification_rule_commands_take_their_flags() {
        let Cmd::Define(DefineCmd::IdentificationRule(a)) =
            Cli::try_parse_from(["aoex-asum", "define", "identification-rule", "--name", "nic", "--keys", "mac,name"]).unwrap().cmd
        else {
            panic!("not define identification-rule")
        };
        assert_eq!((a.name.as_str(), a.keys.clone(), a.class.as_str(), a.priority, a.dry_run), ("nic", vec!["mac".to_string(), "name".to_string()], "", 100, false));
        let Cmd::Define(DefineCmd::IdentificationRule(a)) = Cli::try_parse_from([
            "aoex-asum", "define", "identification-rule", "--name", "p", "--keys", "serial", "--class", "printer", "--priority", "5", "--dry-run",
        ])
        .unwrap()
        .cmd
        else {
            panic!("not define identification-rule")
        };
        assert_eq!((a.class.as_str(), a.priority, a.dry_run), ("printer", 5, true));
        assert!(Cli::try_parse_from(["aoex-asum", "define", "identification-rule", "--name", "x"]).is_err(), "the keys are a must");
        assert!(Cli::try_parse_from(["aoex-asum", "delete", "identification-rule"]).is_err(), "the name is a must");
        let Cmd::Delete(DeleteCmd::IdentificationRule(a)) =
            Cli::try_parse_from(["aoex-asum", "delete", "identification-rule", "--name", "nic", "--dry-run", "true"]).unwrap().cmd
        else {
            panic!("not delete identification-rule")
        };
        assert_eq!((a.name.as_str(), a.dry_run), ("nic", true));
        // `list` alone lists assets; `list identification-rule` the rules, with the global flags
        let Cmd::List(a) = Cli::try_parse_from(["aoex-asum", "list", "identification-rule", "--output", "text", "--store", "/x.redb"]).unwrap().cmd else {
            panic!("not list")
        };
        assert!(matches!(a.what, Some(ListCmd::IdentificationRule(_))));
        assert_eq!((a.common.output.as_str(), a.common.path()), ("text", PathBuf::from("/x.redb")));
        let Cmd::List(a) = Cli::try_parse_from(["aoex-asum", "list", "--class", "pump"]).unwrap().cmd else { panic!("not list") };
        assert!(a.what.is_none());
        // a rule row names what the rule is
        let r = asum_stor::rules::Identify::new("nic", &["mac"]);
        assert_eq!(rule_row(&r), json!({ "name": "nic", "keys": ["mac"], "class": "", "priority": 100 }));
        assert!(rule_text(&r).contains("every class"));
    }

    // tests: set authority, reconcile
    #[test]
    fn set_authority_and_reconcile_take_their_flags() {
        let Cmd::Set(SetCmd::Authority(a)) =
            Cli::try_parse_from(["aoex-asum", "set", "authority", "--facet", "physical.place", "--source", "disc"]).unwrap().cmd
        else {
            panic!("not set authority")
        };
        assert_eq!((a.facet.as_str(), a.source.as_str(), a.dry_run), ("physical.place", "disc", false));
        assert!(Cli::try_parse_from(["aoex-asum", "set", "authority", "--facet", "physical"]).is_err(), "the source is a must");
        let Cmd::Reconcile(a) = Cli::try_parse_from(["aoex-asum", "reconcile"]).unwrap().cmd else { panic!("not reconcile") };
        assert!(a.dry_run, "a reconcile is a dry run unless told otherwise");
        let Cmd::Reconcile(a) = Cli::try_parse_from(["aoex-asum", "reconcile", "--dry-run", "false"]).unwrap().cmd else { panic!("not reconcile") };
        assert!(!a.dry_run);
    }

    // tests: classes
    #[test]
    fn classes_lists_the_builtin_catalogue_with_unique_codes() {
        assert!(Cli::try_parse_from(["aoex-asum", "classes", "--output", "text"]).is_ok());
        let all = builtin_classes();
        assert!(!all.is_empty());
        let mut codes: Vec<&str> = all.iter().map(|c| c.code.as_str()).collect();
        codes.sort_unstable();
        let n = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), n, "a class code is listed once");
        for c in &all {
            assert!(!c.title.trim().is_empty(), "{} has no title", c.code);
            assert_eq!(asum_stor::facets::class_of(&c.code).map(|k| k.code), Some(c.code.clone()));
        }
    }

    // tests: stats
    #[test]
    fn stats_counts_what_the_store_holds() {
        assert!(Cli::try_parse_from(["aoex-asum", "stats", "--store", ""]).is_ok(), "an empty store names the default");
        let empty = AsumStore::in_memory().unwrap();
        assert_eq!((empty.stats().unwrap().asset_count, empty.event_count().unwrap()), (0, 0));
        let s = fixture_store();
        let st = s.stats().unwrap();
        assert_eq!((st.asset_count, st.relationship_count), (3, 1));
        assert!(s.event_count().unwrap() >= 3, "every ingested asset is an event");
        assert!(s.gaps().unwrap().len() <= 3);
    }

    #[test]
    fn the_message_catalog_parses_and_carries_every_number_the_code_emits() {
        let cat = msgh_lib::Catalog::from_yaml(MSG_CATALOG).expect("the catalog parses");
        let src = include_str!("main.rs");
        // the organisations kept apart say theirs from the accounts' library
        let shared: Vec<u16> = usrl_lib::organisations::NUMBERS.into_iter().chain([usrl_lib::organisations::ACROSS_ONLY]).collect();
        let mut numbers: Vec<u16> = shared.clone();
        for pat in ["msg(", "fail(", "refuse("] {
            for (i, _) in src.match_indices(pat) {
                let rest = &src[i + pat.len()..];
                let rest = rest.strip_prefix("if a.real { ").or_else(|| rest.strip_prefix("if a.dry_run { ")).unwrap_or(rest);
                let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
                if end > 0 {
                    if let Ok(n) = rest[..end].parse::<u16>() {
                        numbers.push(n);
                    }
                }
            }
        }
        assert!(numbers.len() > 20 + shared.len(), "the emitted numbers were not found: {numbers:?}");
        for n in numbers {
            assert!(cat.messages.contains_key(&n), "message {n} is emitted but not in the catalog");
        }
        // and every catalogued number is emitted somewhere — but the dry-run
        // block (8120–8129) every family carries, which the shared router of
        // ao-clap (command_spec::dry_run) emits, not this file
        for n in cat.messages.keys().filter(|n| !(8120..=8129).contains(*n)) {
            assert!(shared.contains(n) || src.contains(&format!("{n}")), "message {n} is catalogued but never emitted");
        }
    }
}
