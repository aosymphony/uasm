//! THE REGISTER AS A TABLE AND THE MODEL CATALOGUE, end to end: the compiled
//! binary against a scratch store (`--store` in a temporary directory, no
//! accounts file), the scenario fixtures as the discovered assets and the
//! NetBox device-type files. An export imported into an empty register
//! exports the same table; a dry run lands nothing; two device types become
//! two models of their manufacturer.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures").join(name).display().to_string()
}

/// (ok, stdout, stderr) of one `aoex-asum` run in the scratch directory.
fn asum(t: &Path, args: &[&str]) -> (bool, String, String) {
    asum_as(t, args, &[])
}

fn asum_as(t: &Path, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_aoex-asum"));
    c.args(args)
        .current_dir(t)
        .env("AO_DATA", t.join("data"))
        .env("AO_HOME", t.join("home"))
        .env("AO_USERS_FILE", t.join("no-accounts.toml"))
        .env("AO_ROLES_FILE", t.join("no-roles.yaml"))
        .env("ASUM_COMPILED", "1")
        .env("AO_MODE", "human");
    for k in ["AO_SESSION", "AO_OUTPUT", "AO_DRY_RUN", "AO_TENANT", "AO_ASUM_STORAGE_REGISTER", "AO_ASUM_TENANTS_SEPARATE", "AO_WF_STEP", "AO_RUN_ID", "AO_STEP_PATH", "AO_STEP_ATTEMPT", "AO_STEP_OWN_MARK"] {
        c.env_remove(k);
    }
    c.envs(env.iter().copied());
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

// tests: export assets, import assets
#[test]
fn export_assets_import_assets_into_an_empty_register_and_export_again_the_same() {
    let (_d, t) = scratch();
    let one = t.join("one.db").display().to_string();
    let two = t.join("two.db").display().to_string();
    let (a, b, c) = (fixture("web-01.json"), fixture("db-01.json"), fixture("ct-console.json"));
    ok(&t, &["ingest", "--store", &one, "--files", &a, &b, &c]);
    let csv1 = t.join("one.csv").display().to_string();
    let (_, err) = ok(&t, &["export", "assets", "--store", &one, "--output-file", &csv1]);
    assert!(err.contains("ASUM1087S"), "{err}");
    let table = std::fs::read_to_string(&csv1).unwrap();
    assert!(table.starts_with("id,primary,"), "{table}");
    assert_eq!(table.lines().count(), 4, "a header and three assets: {table}");
    // a dry run reports what it would create and lands nothing
    let dry = json(&t, &["import", "assets", "--file", &csv1, "--dry-run", "true", "--store", &two]);
    assert_eq!(dry["created"], 3, "{dry}");
    assert_eq!(json(&t, &["stats", "--store", &two])["assets"], 0);
    // the real import, then the same table again
    let (_, err) = ok(&t, &["import", "assets", "--file", &csv1, "--store", &two]);
    assert!(err.contains("ASUM1085S"), "{err}");
    let csv2 = t.join("two.csv").display().to_string();
    ok(&t, &["export", "assets", "--store", &two, "--output-file", &csv2]);
    assert_eq!(std::fs::read_to_string(&csv2).unwrap(), table);
    // a refused row lands nothing
    let bad = t.join("bad.csv");
    std::fs::write(&bad, "code,name,colour\nX-1,x,red\n").unwrap();
    let (ok_, _, err) = asum(&t, &["import", "assets", "--file", &bad.display().to_string(), "--class", "pump", "--store", &two]);
    assert!(!ok_ && err.contains("ASUM1133E"), "{err}");
    assert_eq!(json(&t, &["stats", "--store", &two])["assets"], 3);
}

// tests: import models
#[test]
fn import_models_from_netbox_device_type_files_makes_models_of_their_manufacturer() {
    let (_d, t) = scratch();
    let store = t.join("m.db").display().to_string();
    ok(&t, &["define", "manufacturer", "--name", "Hewlett Packard Enterprise", "--aliases", "HPE,hp", "--store", &store]);
    let (a, b) = (fixture("device-types/hpe-dl380-gen11.yaml"), fixture("device-types/hpe-dl360-gen11.yaml"));
    let (_, err) = ok(&t, &["import", "models", "--files", &a, &b, "--store", &store]);
    assert!(err.contains("ASUM1092S"), "{err}");
    let m = json(&t, &["models", "--manufacturer", "hpe", "--store", &store]);
    let models = m["models"].as_array().expect("models");
    assert_eq!(models.len(), 2, "{m}");
    let dl380 = models.iter().find(|x| x["model"] == "ProLiant DL380 Gen11").expect("DL380");
    assert_eq!(dl380["manufacturer"], "Hewlett Packard Enterprise");
    assert_eq!(dl380["part_number"], "P52534-B21");
    assert_eq!(dl380["specs"]["u_height"], 2);
    // a file that is no device type is refused whole
    let bad = t.join("bad.yaml");
    std::fs::write(&bad, "slug: x\n").unwrap();
    let (ok_, _, err) = asum(&t, &["import", "models", "--files", &bad.display().to_string(), "--store", &store]);
    assert!(!ok_ && err.contains("ASUM1136E"), "{err}");
}

/// A STEP OF A WORKFLOW THAT IS STARTED AGAIN writes nothing into the register:
/// the model somebody defined anew since the first start stays, and the answer
/// is the first start's. Counted by the register itself.
#[test]
fn a_repeated_start_of_a_step_imports_no_models_again() {
    let (_d, t) = scratch();
    let store = t.join("m.db").display().to_string();
    let file = t.join("x1.yaml");
    std::fs::write(&file, "manufacturer: Acme\nmodel: X1\npart_number: P1\nu_height: 1\n").unwrap();
    let import = ["import", "models", "--files", file.to_str().unwrap(), "--store", &store];
    let start = |step: &str, n: &str| {
        let (ok, out, err) = asum_as(&t, &import, &[("AO_RUN_ID", "r1"), ("AO_STEP_PATH", step), ("AO_STEP_ATTEMPT", n), ("AO_STEP_OWN_MARK", "1")]);
        assert!(ok, "{err}");
        (out, err)
    };
    let height = || json(&t, &["models", "--manufacturer", "acme", "--store", &store])["models"][0]["specs"]["u_height"].as_i64();
    let (first, _) = start("load", "1");
    assert_eq!(height(), Some(1));
    // somebody defines it anew
    let specs = t.join("specs.yaml");
    std::fs::write(&specs, "u_height: 2\n").unwrap();
    ok(&t, &["define", "model", "--manufacturer", "Acme", "--model", "X1", "--part-number", "P1", "--specs", specs.to_str().unwrap(), "--store", &store]);
    assert_eq!(height(), Some(2));
    let (again, said) = start("load", "2");
    assert!(said.contains("already done"), "{said}");
    assert_eq!((height(), again), (Some(2), first), "the repeated start wrote over what was defined since");
    // another step, and a call by hand, do it
    start("load-more", "1");
    assert_eq!(height(), Some(1));
}
