//! THE ORGANISATIONS OF AN ESTATE KEPT APART (gap X9): with the setting
//! `asum.tenants.separate` on, every organisation of the estate (`aoex usrm
//! list organisations`) has a store of its own, `tenants/<organisation>/asum.redb`
//! beside the estate's — its assets, relationships, aliases, events and gaps. A record of one organisation is in no
//! other's store, so no command of another reaches it — on the command line,
//! in a card, or through the REST API (`aoex asum serve` runs the command
//! with the request's session).
//!
//! WHICH STORE A COMMAND USES is decided by the account behind it (the
//! session it proves, else a service account's key — never `AO_USER`,
//! `USER` or `--by`), reading and changing commands alike, in every access
//! mode:
//!
//! - an account works in the organisation it belongs to and nowhere else:
//!   another `--tenant` and a `--store` elsewhere are refused, and so is an
//!   account of no organisation;
//! - an account holding a role of `asum.tenants.across-roles` (default
//!   `admin,ao-platform-admin`) works in the one it names with `--tenant`,
//!   else in its own, else in the estate's store, and may name a `--store`;
//! - an estate without accounts is one user's: `--tenant` picks the store.
//!
//! TAKING IN ANOTHER STORE (`migrate --source`) reads a file by its path:
//! where organisations are kept apart, only a role across them may. What
//! keeps a person out who can read the files is the files' owner: on a node
//! the stores belong to the service account.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use usrl_lib::gate::Refused;

use crate::{accounts, msg};

/// The setting's environment name: the environment turns it on, never off.
pub const SEPARATE: &str = "AO_ASUM_TENANTS_SEPARATE";
/// The roles that work in every organisation: read from the estate's file only.
pub const ACROSS: &str = "AO_ASUM_TENANTS_ACROSS_ROLES";
/// The estate's settings file of these two, under `$AO_HOME`.
pub const SETTINGS_FILE: &str = "config/asum/asum.env";
/// The organisation a command started by another one is asked to work in
/// (a card, a rule's action): `--tenant`'s default. A request only — the
/// account behind the command decides again.
pub const TENANT_ENV: &str = "AO_TENANT";
/// `KEY=value` of an env file, read in the fleet's one env dialect
/// (`fndn_prim::envfile`: `export `, matching quotes, the last one wins).
fn env_file_value(path: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    fndn_prim::envfile::value(&text, name).map(str::to_string)
}

/// The estate's own answer: a person's environment never loosens it.
fn estate(name: &str) -> Option<String> {
    let home = fndn_prim::place::home_given(&|k| std::env::var(k).ok())?;
    env_file_value(&home.join(SETTINGS_FILE), name)
}

fn on(v: Option<String>) -> bool {
    v.is_some_and(|v| matches!(v.trim(), "true" | "on" | "1" | "yes"))
}

/// On when the estate's file or the environment says so, or when the asset
/// management whose register this is keeps them apart (`eamp.tenants.separate`).
pub fn separate() -> bool {
    on(estate(SEPARATE)) || on(std::env::var(SEPARATE).ok()) || usrl_lib::tenants::separate()
}

/// The roles that work in every organisation: the asset management's where its
/// switch alone keeps the registers apart.
fn across() -> Vec<String> {
    if !on(estate(SEPARATE)) && !on(std::env::var(SEPARATE).ok()) && usrl_lib::tenants::separate() {
        return usrl_lib::tenants::across_roles();
    }
    estate(ACROSS).unwrap_or_else(|| "admin,ao-platform-admin".into()).split(',').map(str::trim).filter(|r| !r.is_empty()).map(String::from).collect()
}

/// An organisation's store beside the estate's `base`, under the same file name.
pub fn store_of(base: &Path, tenant: &str) -> PathBuf {
    let file = base.file_name().map(PathBuf::from).unwrap_or_else(|| "store.redb".into());
    base.parent().unwrap_or(Path::new("")).join("tenants").join(tenant).join(file)
}

/// An organisation's name as a store directory takes it.
pub fn is_name(t: &str) -> bool {
    !t.is_empty() && !t.starts_with('.') && t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c))
}

/// Who asks, as far as this decision goes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asker {
    pub user: String,
    /// its organisation; empty = none
    pub own: String,
    /// works in every organisation
    pub across: bool,
}

#[derive(Debug, PartialEq)]
pub enum No {
    /// an account of no organisation
    Unaffiliated,
    /// another organisation's work
    Other(String),
    /// a store named outside its organisation
    Store(PathBuf),
}

/// THE DECISION, without its surroundings: the organisation of this command
/// ("" = the estate's store) and its store.
pub fn decide(base: &Path, named: Option<&Path>, tenant: &str, asker: &Asker) -> Result<(String, PathBuf), No> {
    let named = named.filter(|p| !p.as_os_str().is_empty());
    if asker.across {
        return Ok(match (tenant, named) {
            (t, _) if !t.is_empty() => (t.to_string(), store_of(base, t)),
            (_, Some(p)) => (String::new(), p.to_path_buf()),
            _ if !asker.own.is_empty() => (asker.own.clone(), store_of(base, &asker.own)),
            _ => (String::new(), base.to_path_buf()),
        });
    }
    if asker.own.is_empty() {
        return Err(No::Unaffiliated);
    }
    if !tenant.is_empty() && tenant != asker.own {
        return Err(No::Other(tenant.into()));
    }
    let own = store_of(base, &asker.own);
    match named {
        Some(p) if p != own => Err(No::Store(p.to_path_buf())),
        _ => Ok((asker.own.clone(), own)),
    }
}

/// `--tenant` as given on the command line.
static FLAG: OnceLock<String> = OnceLock::new();
/// The organisation this command works in, once decided.
static DECIDED: OnceLock<String> = OnceLock::new();
/// Whether the account behind this command works in every organisation.
static WIDE: OnceLock<bool> = OnceLock::new();

/// Keep the command line's `--tenant`.
pub fn set_flag(t: &str) {
    let _ = FLAG.set(t.trim().to_string());
}

/// The organisation of an event's source (`/ao/<family>/tenants/<organisation>`,
/// what `aoex icsm publish changes` sends for an organisation's records).
pub fn of_source(source: &str) -> String {
    source.split_once("/tenants/").map(|(_, t)| t.split('/').next().unwrap_or("").to_string()).unwrap_or_default()
}

/// What the starter of this command asked for: `AO_TENANT`, else the
/// organisation of the event (`AO_EVENT_SOURCE`) a trigger started it for.
fn asked_by_starter() -> String {
    let env = |k: &str| std::env::var(k).map(|v| v.trim().to_string()).unwrap_or_default();
    Some(env(TENANT_ENV)).filter(|t| !t.is_empty()).unwrap_or_else(|| of_source(&env("AO_EVENT_SOURCE")))
}

fn refuse(number: u16, params: &[(&str, &str)]) -> ! {
    msg(number, params);
    std::process::exit(1)
}

/// THE STORE OF THIS COMMAND: `base` is the estate's store (`$AO_ASUM_STORAGE_REGISTER`,
/// else the data root's), `named` the `--store` flag. A refusal ends the run
/// before any store is opened.
pub fn store(base: PathBuf, named: Option<&Path>) -> PathBuf {
    let flag = FLAG.get().cloned().unwrap_or_default();
    let named = named.filter(|p| !p.as_os_str().is_empty());
    if !separate() {
        if !flag.is_empty() {
            refuse(9050, &[("tenant", &flag)]);
        }
        return named.map(Path::to_path_buf).unwrap_or(base);
    }
    // a command another one started: the organisation it was asked to work
    // in, else the one of the event a trigger started it for
    let flag = if flag.is_empty() { asked_by_starter() } else { flag };
    if !flag.is_empty() && !is_name(&flag) {
        refuse(9054, &[("name", &flag)]);
    }
    let asker = if !accounts::GATE.enrolled() {
        Asker { across: true, ..Default::default() }
    } else {
        let auth = usrl_lib::Auth::new();
        let id = match accounts::GATE.identify(&auth) {
            Ok((id, _)) => id,
            Err(Refused::NoSession) => refuse(9010, &[("command", "asum")]),
            Err(_) => refuse(9011, &[]),
        };
        let wide = across();
        let a = Asker { own: auth.organisation_of(&id.user), across: id.roles.iter().any(|r| wide.contains(r)), user: id.user };
        if a.across && !flag.is_empty() && !auth.organisation_known(&flag) {
            refuse(9055, &[("tenant", &flag)]);
        }
        a
    };
    match decide(&base, named, &flag, &asker) {
        Ok((t, p)) => {
            let _ = DECIDED.set(t);
            let _ = WIDE.set(asker.across);
            p
        }
        Err(No::Unaffiliated) => refuse(9051, &[("user", &asker.user)]),
        Err(No::Other(t)) => refuse(9052, &[("user", &asker.user), ("own", &asker.own), ("tenant", &t)]),
        Err(No::Store(p)) => refuse(9053, &[("user", &asker.user), ("own", &asker.own), ("store", &p.display().to_string())]),
    }
}

/// A command only a role across the organisations runs where they are kept
/// apart (after [`store`] decided).
pub fn across_only(command: &str) {
    if separate() && !WIDE.get().copied().unwrap_or(false) {
        refuse(9056, &[("command", command)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "/data/asum/asum.redb";

    fn ask(tenant: &str, named: &str, own: &str, across: bool) -> Result<PathBuf, No> {
        decide(Path::new(BASE), Some(Path::new(named)), tenant, &Asker { user: "ann".into(), own: own.into(), across }).map(|(_, p)| p)
    }

    // tests: --tenant
    #[test]
    fn an_account_works_in_its_own_organisation_and_nowhere_else() {
        let acme = PathBuf::from("/data/asum/tenants/acme/asum.redb");
        assert_eq!(ask("", "", "acme", false), Ok(acme.clone()));
        assert_eq!(ask("acme", "", "acme", false), Ok(acme.clone()));
        assert_eq!(ask("", acme.to_str().unwrap(), "acme", false), Ok(acme));
        assert_eq!(ask("globex", "", "acme", false), Err(No::Other("globex".into())));
        assert_eq!(ask("", BASE, "acme", false), Err(No::Store(BASE.into())));
        assert_eq!(ask("", "/data/asum/tenants/globex/asum.redb", "acme", false), Err(No::Store("/data/asum/tenants/globex/asum.redb".into())));
        assert_eq!(ask("", "", "", false), Err(No::Unaffiliated));
        // naming an organisation does not make one a member
        assert_eq!(ask("acme", "", "", false), Err(No::Unaffiliated));
    }

    #[test]
    fn a_role_across_organisations_names_the_one_it_works_in() {
        assert_eq!(ask("globex", "", "acme", true), Ok("/data/asum/tenants/globex/asum.redb".into()));
        assert_eq!(ask("", "", "acme", true), Ok("/data/asum/tenants/acme/asum.redb".into()));
        assert_eq!(ask("", "", "", true), Ok(BASE.into()));
        assert_eq!(ask("", "/tmp/x.redb", "", true), Ok("/tmp/x.redb".into()));
    }

    #[test]
    fn the_keys_of_two_organisations_never_meet() {
        let base = Path::new("/d/asim/asim.redb");
        assert_eq!(store_of(base, "acme"), PathBuf::from("/d/asim/tenants/acme/asim.redb"));
        assert_ne!(store_of(base, "acme"), store_of(base, "acme-2"));
        for bad in ["", "../globex", ".hidden", "Acme", "a/b", "a b"] {
            assert!(!is_name(bad), "{bad:?}");
        }
        assert!(is_name("acme") && is_name("acme-2.de_x"));
    }

    #[test]
    fn an_events_source_names_its_organisation() {
        assert_eq!(of_source("/ao/icsf/tenants/acme"), "acme");
        assert_eq!(of_source("/ao/icsf"), "");
        assert_eq!(of_source("/ao/icsf/tenants/acme/x"), "acme");
    }

    #[test]
    fn the_settings_file_line_is_read_with_or_without_quotes() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x.env");
        std::fs::write(&f, "# by cfgs\nexport AO_ASUM_TENANTS_SEPARATE=\"true\"\nAO_X=1\n").unwrap();
        assert_eq!(env_file_value(&f, SEPARATE).as_deref(), Some("true"));
        assert_eq!(env_file_value(&f, ACROSS), None);
    }
}
