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

use std::path::PathBuf;

/// THE PERMISSION a changing verb needs: which roles grant it is the
/// estate's roles file (`aoex user role define`).
pub const WRITE: &[&str] = &["change"];

/// Who is asking. (uasm names the account in the events it writes;
/// the fields are the plane's answer.)
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct Caller {
    pub user: String,
    pub roles: Vec<String>,
    /// no accounts on this estate: nobody's login was checked
    pub local: bool,
}

/// Why the caller may not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// accounts are enrolled and no session was passed
    NoSession,
    /// the session does not verify (expired, another estate's key)
    BadSession,
    /// the account's roles grant none of the permissions the verb needs
    NoRole { user: String, need: String },
    /// `--by` names another account than the signed-in one
    ByOther { user: String, by: String },
}

/// `AO_USERS_FILE`, else `$AO_DATA/ao/users.toml` — the account plane's
/// own default, read here only to know whether accounts exist.
fn users_file() -> PathBuf {
    match std::env::var("AO_USERS_FILE") {
        Ok(f) if !f.is_empty() => PathBuf::from(f),
        _ => PathBuf::from(std::env::var("AO_DATA").unwrap_or_else(|_| "/dat/ao".into()))
            .join("ao")
            .join("users.toml"),
    }
}

/// Are accounts enrolled on this estate?
fn enrolled() -> bool {
    std::fs::read_to_string(users_file()).is_ok_and(|t| t.contains("[[users]]"))
}

fn local_user(by: Option<&str>) -> String {
    by.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("AO_USER").ok().filter(|u| !u.is_empty()))
        .or_else(|| std::env::var("USER").ok().filter(|u| !u.is_empty()))
        .unwrap_or_else(|| "operator".into())
}

/// THE CALLER of a changing verb, checked against the permissions it needs.
pub fn caller(need: &[&str], by: Option<&str>) -> Result<Caller, Refused> {
    if !enrolled() {
        return Ok(Caller { user: local_user(by), roles: Vec::new(), local: true });
    }
    let token = std::env::var("AO_SESSION").ok().filter(|t| !t.is_empty()).ok_or(Refused::NoSession)?;
    // the account plane reads the same users file (AO_USERS_FILE /
    // $AO_DATA/ao/users.toml) and the session key beside it
    let auth = user_lib::Auth::new();
    let id = auth.session(&token).ok_or(Refused::BadSession)?;
    check(id.user, id.roles, need, by, &|rs, p| auth.permits(rs, p))
}

/// The permission and `--by` rules for a verified account; `permits`
/// answers whether roles grant a permission (the roles file).
pub fn check(user: String, roles: Vec<String>, need: &[&str], by: Option<&str>, permits: &dyn Fn(&[String], &str) -> bool) -> Result<Caller, Refused> {
    if !need.iter().any(|p| permits(&roles, p)) {
        return Err(Refused::NoRole { user, need: need.join(" or ") });
    }
    if let Some(b) = by.map(str::trim).filter(|b| !b.is_empty()) {
        if !b.eq_ignore_ascii_case(&user) {
            return Err(Refused::ByOther { user, by: b.to_string() });
        }
    }
    Ok(Caller { user, roles, local: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the DEFAULT roles file's answer
    fn dflt(rs: &[String], p: &str) -> bool {
        user_lib::RolesFile::default_file().permits(rs, p)
    }

    /// a site's role from the roles file — "auditor" = read +
    /// audit-export — may not change records; granted `change`, it may
    #[test]
    fn a_role_from_the_file_decides_without_code() {
        let mut f = user_lib::RolesFile::default_file();
        f.roles.push(user_lib::RoleDef { name: "auditor".into(), description: String::new(), permissions: vec!["read".into(), "audit-export".into()] });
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
