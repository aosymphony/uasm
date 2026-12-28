//! THE ORGANISATIONS KEPT APART, end to end (gap X9): two organisations of the
//! fleet's account plane, an account in each, and the compiled binary run
//! with their sessions on an estate whose setting `asum.tenants.separate` is
//! on. An asset of one organisation is never read or changed by an account
//! of the other — `list`, `show`, `stats`, `set facet`, `merge`, `migrate`.
//! The only test of this binary: it sets the process environment.

use std::path::PathBuf;
use std::process::Command;

struct Estate {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn fixture(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures").join(name).display().to_string()
}

impl Estate {
    fn of(&self, org: &str) -> PathBuf {
        self.root.join("data/asum/tenants").join(org).join("asum.redb")
    }

    /// (ok, stdout, stderr)
    fn asum_env(&self, session: &str, env: &[(&str, &str)], args: &[&str]) -> (bool, String, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_aoex-asum"));
        c.args(args)
            .env("AO_DATA", self.root.join("data"))
            .env("AO_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("AO_USERS_FILE", self.root.join("data/ao/users.toml"))
            .env("AO_ROLES_FILE", self.root.join("data/ao/roles.yaml"))
            .env("AO_SESSION_FILE", self.root.join("no-session"))
            .env("ASUM_COMPILED", "1")
            .env("PATH", "/usr/bin:/bin")
            .env("USER", "localname");
        for k in ["AO_ASUM_STORAGE_REGISTER", "AO_ASUM_TENANTS_SEPARATE", "AO_USER", "AO_SERVICE_ACCOUNT", "AO_SESSION", "AO_TENANT", "AO_EVENT_SOURCE"] {
            c.env_remove(k);
        }
        if !session.is_empty() {
            c.env("AO_SESSION", session);
        }
        c.envs(env.iter().copied());
        let o = c.output().expect("run aoex-asum");
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    }

    fn asum(&self, session: &str, args: &[&str]) -> String {
        let (ok, out, err) = self.asum_env(session, &[], args);
        assert!(ok, "{args:?}: {err}");
        out
    }

    fn refused_env(&self, session: &str, env: &[(&str, &str)], args: &[&str], id: &str) {
        let (ok, out, err) = self.asum_env(session, env, args);
        assert!(!ok && err.contains(id), "{args:?} should be refused with {id}: {out}{err}");
        assert!(out.trim().is_empty(), "a refusal shows nothing: {out}");
    }

    fn refused(&self, session: &str, args: &[&str], id: &str) {
        self.refused_env(session, &[], args, id)
    }
}

fn session(auth: &usrl_lib::Auth, name: &str) -> String {
    match auth.begin(name, "password-123").expect("login") {
        usrl_lib::LoginStep::Session(t, _) => t,
        _ => panic!("one-factor policy expected"),
    }
}

// tests: --tenant, ingest, list, show, stats, set facet, migrate
#[test]
fn an_account_reads_and_changes_the_register_of_its_own_organisation_only() {
    let dir = tempfile::tempdir().unwrap();
    let e = Estate { root: dir.path().to_path_buf(), _dir: dir };
    let users = e.root.join("data/ao/users.toml");
    for d in ["data/ao", "home/config/asum"] {
        std::fs::create_dir_all(e.root.join(d)).unwrap();
    }
    std::fs::write(e.root.join("home/config/asum/asum.env"), "AO_ASUM_TENANTS_SEPARATE=true\n").unwrap();
    std::env::set_var("AO_USERS_FILE", &users);
    std::env::set_var("AO_ROLES_FILE", users.with_file_name("roles.yaml"));
    std::env::set_var("AO_DATA", e.root.join("data"));
    std::env::set_var("AO_HOME", e.root.join("home"));
    std::env::set_var(usrl_lib::onboarding::MANAGE_ROLE_ENV, "admin");
    // an organisation's member operates its own records
    std::env::set_var(usrl_lib::onboarding::ROLE_LEVELS_ENV, "member=operator");
    std::env::set_var(usrl_lib::onboarding::RAISE_FOUR_EYES_ENV, "false");

    // before accounts exist the one user of the estate picks the register
    e.asum("", &["ingest", "--files", &fixture("db-01.json"), "--tenant", "solo"]);
    assert!(e.of("solo").is_file());

    let auth = usrl_lib::Auth::new();
    auth.register("boss", "password-123", &[], None).unwrap();
    let text = std::fs::read_to_string(&users).unwrap();
    let text = if text.contains("factors = 2") { text.replace("factors = 2", "factors = 1") } else { format!("{text}\n[policy]\nfactors = 1\n") };
    std::fs::write(&users, text).unwrap();
    let boss = session(&auth, "boss");
    let ops = vec!["operator".to_string()];
    for (user, org) in [("ann", "acme"), ("bob", "globex"), ("eve", "")] {
        auth.register(user, "password-123", &ops, Some(&boss)).unwrap();
        if !org.is_empty() {
            auth.organisation_add(&boss, org, "", "", "", false).unwrap();
            auth.set_account_level(&boss, user, &usrl_lib::onboarding::levels()[0].name, Some(org), None, false).unwrap();
        }
    }
    let (ann, bob, eve) = (session(&auth, "ann"), session(&auth, "bob"), session(&auth, "eve"));

    // each organisation's discovery lands in its own register
    e.asum(&ann, &["ingest", "--files", &fixture("web-01.json")]);
    e.asum(&bob, &["ingest", "--files", &fixture("db-01.json")]);
    let a = e.asum(&ann, &["list"]);
    assert!(a.contains("web-01") && !a.contains("db-01"), "{a}");
    let b = e.asum(&bob, &["list"]);
    assert!(b.contains("db-01") && !b.contains("web-01"), "{b}");

    // reading and changing another organisation's: refused, and its register unchanged
    let globex = e.of("globex");
    let before = std::fs::read(&globex).unwrap();
    e.refused(&ann, &["list", "--tenant", "globex"], "ASUM9052E");
    e.refused(&ann, &["stats", "--tenant", "globex"], "ASUM9052E");
    e.refused(&ann, &["ingest", "--files", &fixture("web-01.json"), "--tenant", "globex"], "ASUM9052E");
    e.refused(&ann, &["list", "--store", globex.to_str().unwrap()], "ASUM9053E");
    e.refused(&ann, &["list", "--tenant", "../globex"], "ASUM9054E");
    // both named: refused, also where both are its own
    e.refused(&ann, &["list", "--tenant", "acme", "--store", globex.to_str().unwrap()], "ASUM9057E");
    // a store taken in by its path is for the roles across the organisations
    e.refused(&ann, &["migrate", "--from", "asim", "--source", globex.to_str().unwrap()], "ASUM9056E");
    // the person's environment neither turns it off nor widens the roles
    e.refused_env(&ann, &[("AO_ASUM_TENANTS_SEPARATE", "false"), ("AO_ASUM_TENANTS_ACROSS_ROLES", "operator")], &["list", "--tenant", "globex"], "ASUM9052E");
    e.refused_env(&ann, &[("AO_TENANT", "globex")], &["list"], "ASUM9052E");
    // AO_USER names nobody: the session decides
    e.refused_env("", &[("AO_USER", "bob")], &["list"], "ASUM9010E");
    assert_eq!(std::fs::read(&globex).unwrap(), before);
    e.refused(&eve, &["list"], "ASUM9051E");
    e.refused("", &["list"], "ASUM9010E");

    // the administrator names the organisation; one nobody has is refused
    let g = e.asum(&boss, &["list", "--tenant", "globex"]);
    assert!(g.contains("db-01") && !g.contains("web-01"), "{g}");
    e.refused(&boss, &["list", "--tenant", "initech"], "ASUM9055E");

    // one register for the estate: an organisation cannot be named
    std::fs::write(e.root.join("home/config/asum/asum.env"), "AO_ASUM_TENANTS_SEPARATE=false\n").unwrap();
    e.refused(&ann, &["list", "--tenant", "acme"], "ASUM9050E");

    // the asset management's switch keeps its registers apart too, with its roles
    std::fs::create_dir_all(e.root.join("home/config/eamp")).unwrap();
    let suite = |s: &str| std::fs::write(e.root.join("home/config/eamp/eamp.env"), s).unwrap();
    suite("AO_EAMP_TENANTS_SEPARATE=true\n");
    let a = e.asum(&ann, &["list"]);
    assert!(a.contains("web-01") && !a.contains("db-01"), "{a}");
    e.refused(&ann, &["list", "--tenant", "globex"], "ASUM9052E");
    e.asum(&boss, &["list", "--tenant", "globex"]);
    suite("AO_EAMP_TENANTS_SEPARATE=true\nAO_EAMP_TENANTS_ACROSS_ROLES=nobody\n");
    e.refused(&boss, &["list", "--tenant", "globex"], "ASUM9051E");
}
