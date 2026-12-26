//! A BUILDING'S HANDOVER, end to end: the compiled binary reads a COBie
//! workbook into a scratch store — a dry run first, then the places, the
//! models and the assets; again without a duplicate; a type without a class
//! and a file that is no workbook refused.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures").join(name).display().to_string()
}

/// (ok, stdout, stderr) of one `aoex-asum` run in the scratch directory.
fn asum(t: &Path, args: &[&str]) -> (bool, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_aoex-asum"));
    c.args(args)
        .current_dir(t)
        .env("AO_DATA", t.join("data"))
        .env("AO_HOME", t.join("home"))
        .env("AO_USERS_FILE", t.join("no-accounts.toml"))
        .env("AO_ROLES_FILE", t.join("no-roles.yaml"))
        .env("ASUM_COMPILED", "1")
        .env("AO_MODE", "human");
    for k in ["AO_SESSION", "AO_OUTPUT", "AO_DRY_RUN", "AO_TENANT", "AO_ASUM_STORAGE_REGISTER", "AO_ASUM_TENANTS_SEPARATE", "AO_WF_STEP"] {
        c.env_remove(k);
    }
    let o = c.output().expect("run aoex-asum");
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

fn ok(t: &Path, args: &[&str]) -> (String, String) {
    let (ok, out, err) = asum(t, args);
    assert!(ok, "{args:?}: {err}");
    (out, err)
}

fn json(t: &Path, args: &[&str]) -> serde_json::Value {
    let mut a = args.to_vec();
    a.extend_from_slice(&["--output", "json"]);
    let (out, _) = ok(t, &a);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}: {out}"))
}

fn scratch() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().to_path_buf();
    std::fs::create_dir_all(p.join("data")).unwrap();
    std::fs::create_dir_all(p.join("home")).unwrap();
    (d, p)
}

// tests: import cobie
#[test]
fn import_cobie_makes_the_places_the_models_and_the_assets_of_a_handover() {
    let (_d, t) = scratch();
    let book = t.join("handover.xlsx").display().to_string();
    let made = Command::new("python3").args([&fixture("cobie-workbook.py"), &book]).status().expect("python3");
    assert!(made.success());
    let store = t.join("asum.redb").display().to_string();
    let map = t.join("classes.yaml").display().to_string();
    std::fs::write(&map, "Pumps: pump\nLow-voltage panel: electrical-panel\n").unwrap();

    let dry = json(&t, &["import", "cobie", "--file", &book, "--map", &map, "--dry-run", "true", "--store", &store]);
    assert_eq!((dry["places"].as_u64(), dry["models"].as_u64(), dry["created"].as_u64()), (Some(5), Some(2), Some(3)));
    assert_eq!(json(&t, &["stats", "--store", &store])["assets"], 0, "a dry run writes nothing");

    let (_, err) = ok(&t, &["import", "cobie", "--file", &book, "--map", &map, "--store", &store]);
    assert!(err.contains("ASUM1155S") && err.contains("facility PS1"), "{err}");
    let p = json(&t, &["show", "--code", "cobie:PS1/P-101", "--store", &store]);
    assert_eq!(p["class"], "pump");
    assert_eq!(p["asset"]["facets"]["physical"]["serial"], "4711");
    assert_eq!(p["asset"]["facets"]["physical"]["manufacturer"], "Example Pumps");
    assert_eq!(p["asset"]["facets"]["physical"]["place"], "PS1/R01");
    let (places, _) = ok(&t, &["list", "places", "--store", &store, "--output", "human"]);
    assert!(places.contains("PS1/R02") && places.contains("Pump hall"), "{places}");

    let (_, err) = ok(&t, &["import", "cobie", "--file", &book, "--map", &map, "--store", &store]);
    assert!(err.contains("0 asset(s) created, 3 updated"), "{err}");

    // the panel's class is named nowhere
    std::fs::write(&map, "Pumps: pump\n").unwrap();
    let (ok_, _, err) = asum(&t, &["import", "cobie", "--file", &book, "--map", &map, "--store", &store]);
    assert!(!ok_ && err.contains("ASUM1156W") && err.contains("Component row 4") && err.contains("ASUM1157E"), "{err}");
    let (ok_, _, err) = asum(&t, &["import", "cobie", "--file", &map, "--class", "pump", "--store", &store]);
    assert!(!ok_ && err.contains("ASUM1158E"), "{err}");
}
