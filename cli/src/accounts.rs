//! WHO IS ASKING — the fleet's account plane (`ao-user`), consumed, not
//! re-implemented.
//!
//! An estate WITH accounts (a `users.toml` that holds users) enforces: a
//! changing verb needs the caller's session — the bearer token a login
//! issued, passed as `AO_SESSION` (the GUI, the API and the workflow
//! engine hand it down) — and a role the verb needs; `admin` passes every
//! check; the account the session names is the one the message journal
//! records. An estate WITHOUT accounts is the local single-user mode (the
//! rule wfen's operator verbs follow): the actor is `AO_USER`, else
//! `USER` — the name was not checked.
//!
//! Reading verbs are not gated: they change nothing, and the store file's
//! own permissions are what keeps a reader out.
//!
//! THE GATE is the account plane's own (`usrl_lib::gate`, the strict
//! policy: an estate with accounts always enforces, the session is
//! `AO_SESSION`); this module names only what the family's verbs need.

use usrl_lib::gate::Gate;
pub use usrl_lib::gate::{Caller, Refused};

/// The family's gate.
pub const GATE: Gate = Gate::strict("uasm");

/// THE PERMISSION a changing verb needs: which roles grant it is the
/// estate's roles file (`aoex usrm role define`).
pub const WRITE: &[&str] = &["change"];

/// THE CALLER of a changing verb, checked against the permissions it needs.
pub fn caller(need: &[&str], by: Option<&str>) -> Result<Caller, Refused> {
    GATE.caller("", need, by)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(user: String, roles: Vec<String>, need: &[&str], by: Option<&str>, permits: &dyn Fn(&[String], &str) -> bool) -> Result<Caller, Refused> {
        usrl_lib::gate::check(user, roles, "session", need, by, permits)
    }

    /// the DEFAULT roles file's answer
    fn dflt(rs: &[String], p: &str) -> bool {
        usrl_lib::RolesFile::default_file().permits(rs, p)
    }

    /// a site's role from the roles file — "auditor" = read +
    /// audit-export — may not change records; granted `change`, it may
    #[test]
    fn a_role_from_the_file_decides_without_code() {
        let mut f = usrl_lib::RolesFile::default_file();
        f.roles.push(usrl_lib::RoleDef { name: "auditor".into(), description: String::new(), permissions: vec!["read".into(), "audit-export".into()] });
        let aud = vec!["auditor".to_string()];
        assert!(check("ann".into(), aud.clone(), WRITE, None, &|rs, p| f.permits(rs, p)).is_err());
        f.roles.last_mut().unwrap().permissions.push("change".into());
        assert!(check("ann".into(), aud, WRITE, None, &|rs, p| f.permits(rs, p)).is_ok());
    }

    #[test]
    fn a_role_admin_or_the_named_one_passes_and_by_must_be_the_account() {
        let ops = vec!["operator".to_string()];
        assert_eq!(check("ann".into(), ops.clone(), WRITE, None, &dflt).unwrap().user, "ann");
        assert_eq!(check("ann".into(), ops.clone(), WRITE, Some("ANN"), &dflt).unwrap().user, "ann");
        assert!(check("root".into(), vec!["admin".into()], WRITE, None, &dflt).is_ok());
        assert_eq!(
            check("ann".into(), ops, WRITE, Some("bob"), &dflt).unwrap_err(),
            Refused::ByOther { user: "ann".into(), by: "bob".into() }
        );
        assert!(check("v".into(), vec!["viewer".into()], WRITE, None, &dflt).is_err());
    }
}
