//! ROLES FROM THE FLEET'S ACCOUNT PLANE, end to end: an
//! estate with enrolled accounts, sessions minted by ao-user, and the
//! compiled binary run with `AO_SESSION` the way the GUI, the API and the
//! workflow engine hand it down. Everything lives in a temporary
//! directory; this is the only test in this binary because it sets the
//! process environment.

use std::path::Path;
use std::process::Command;

fn uasm(data: &Path, users: &Path, session: Option<&str>, args: &[&str]) -> (bool, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_aoex-uasm"));
    c.args(args)
        .env("AO_DATA", data)
        .env("AO_USERS_FILE", users)
        // hermetic: the roles file beside the scratch store
        .env("AO_ROLES_FILE", users.with_file_name("roles.yaml"))
        .env("UASM_COMPILED", "1")
        .env_remove("AO_SESSION");
    if let Some(s) = session {
        c.env("AO_SESSION", s);
    }
    let out = c.output().expect("run aoex-uasm");
    (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn session(auth: &usrl_lib::Auth, name: &str) -> String {
    match auth.begin(name, "password-123").expect("login") {
        usrl_lib::LoginStep::Session(t, _) => t,
        _ => panic!("one-factor policy expected"),
    }
}

#[test]
fn a_change_needs_a_session_and_the_change_permission() {
    let dir = tempfile::tempdir().unwrap();
    let users = dir.path().join("ao").join("users.toml");
    let data = dir.path().join("data");
    let store = dir.path().join("uasm.redb");
    let store_s = store.display().to_string();
    std::env::set_var("AO_USERS_FILE", &users);
    std::env::set_var("AO_ROLES_FILE", users.with_file_name("roles.yaml"));
    let auth = usrl_lib::Auth::new();
    auth.register("boss", "password-123", &[], None).unwrap();
    let text = std::fs::read_to_string(&users).unwrap();
    let text = if text.contains("factors = 2") { text.replace("factors = 2", "factors = 1") } else { format!("{text}\n[policy]\nfactors = 1\n") };
    std::fs::write(&users, text).unwrap();
    let boss = session(&auth, "boss");
    auth.register("vic", "password-123", &["viewer".to_string()], Some(&boss)).unwrap();
    auth.register("ann", "password-123", &["operator".to_string()], Some(&boss)).unwrap();
    let (vic, ann) = (session(&auth, "vic"), session(&auth, "ann"));

    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures");
    let pasm_src = fixtures.join("pasm-assets.json").display().to_string();
    let web = fixtures.join("web-01.json").display().to_string();
    let ingest = ["ingest", "--store", &store_s, "--files", &web];
    let (ok, err) = uasm(&data, &users, None, &ingest);
    assert!(!ok && err.contains("UASM9010E"), "{err}");
    let (ok, err) = uasm(&data, &users, Some("forged.token"), &ingest);
    assert!(!ok && err.contains("UASM9011E"), "{err}");
    let (ok, err) = uasm(&data, &users, Some(&vic), &ingest);
    assert!(!ok && err.contains("UASM9012E"), "{err}");
    assert!(!store.exists(), "nothing written by a refused caller");
    let (ok, err) = uasm(&data, &users, Some(&ann), &ingest);
    assert!(ok, "{err}");
    // a real migration needs the role; its dry run changes nothing and does not
    let real = ["migrate", "--from", "pasm", "--source", &pasm_src, "--real", "true", "--store", &store_s];
    let (ok, err) = uasm(&data, &users, Some(&vic), &real);
    assert!(!ok && err.contains("UASM9012E"), "{err}");
    let (ok, err) = uasm(&data, &users, None, &["migrate", "--from", "pasm", "--source", &pasm_src, "--store", &store_s]);
    assert!(ok && err.contains("UASM1030I"), "{err}");
    let (ok, err) = uasm(&data, &users, Some(&boss), &real);
    assert!(ok && err.contains("UASM1031S"), "{err}");
    // the events a changing verb writes name the account
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_aoex-uasm"))
        .args(["show", "--code", "pasm:PMP-01", "--store", &store_s])
        .env("AO_DATA", &data)
        .env("AO_USERS_FILE", &users)
        .env("UASM_COMPILED", "1")
        .output()
        .unwrap();
    let shown: serde_json::Value = serde_json::from_slice(&out.stdout).expect("show answers JSON");
    let last = shown["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["what"], "migrated");
    assert_eq!(last["data"]["by"], "boss");
    // a merge dry run is not gated; a real one is
    assert!(uasm(&data, &users, None, &["merge", "--store", &store_s]).0);
    let (ok, err) = uasm(&data, &users, None, &["merge", "--dry-run", "false", "--store", &store_s]);
    assert!(!ok && err.contains("UASM9010E"), "{err}");
    // reading is not gated
    assert!(uasm(&data, &users, None, &["list", "--store", &store_s]).0);
}
