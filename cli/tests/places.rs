//! THE PLACES, end to end: the compiled binary against a scratch store. A
//! site, a building and a room; two assets at them by the code and by what
//! another register calls the place; the list with what is in each; the
//! assets of a building with and without what lies in it; the refusals.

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

// tests: define place, list places, delete place, list, show
#[test]
fn define_place_list_places_and_the_assets_below_one() {
    let (_d, t) = scratch();
    let st = t.join("asum.db").display().to_string();
    let (a, b) = (fixture("web-01.json"), fixture("db-01.json"));
    ok(&t, &["ingest", "--store", &st, "--files", &a, &b]);
    let ids: Vec<String> = json(&t, &["list", "--store", &st]).as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 2);
    let (_, err) = ok(&t, &["define", "place", "--place", "HAL", "--place-kind", "site", "--name", "Hall", "--coordinates", "-51.48,11.97", "--store", &st]);
    assert!(err.contains("ASUM1148S"), "{err}");
    ok(&t, &["define", "place", "--place", "HAL-B1", "--place-kind", "building", "--parent", "HAL", "--aliases", "plnt:PH1", "--store", &st]);
    ok(&t, &["define", "place", "--place", "HAL-B1-R2", "--place-kind", "room", "--parent", "HAL-B1", "--store", &st]);
    ok(&t, &["set", "facet", "--id", &ids[0], "--facet", "physical", "--set", "place=plnt:PH1", "--store", &st]);
    ok(&t, &["set", "facet", "--id", &ids[1], "--facet", "physical", "--set", "place=hal-b1-r2", "--store", &st]);
    let places = json(&t, &["list", "places", "--store", &st]);
    let row = |i: usize| (places[i]["place"].as_str().unwrap().to_string(), places[i]["assets"].as_u64().unwrap(), places[i]["assets_below"].as_u64().unwrap());
    assert_eq!([row(0), row(1), row(2)], [("HAL".into(), 0, 2), ("HAL-B1".into(), 1, 2), ("HAL-B1-R2".into(), 1, 1)]);
    let at = |place: &str, below: &str| json(&t, &["list", "--place", place, "--below", below, "--store", &st]).as_array().unwrap().len();
    assert_eq!((at("HAL", "true"), at("HAL", "false"), at("plnt:PH1", "true"), at("HAL-B1", "false"), at("HAL-B1-R2", "true")), (2, 0, 2, 1, 1));
    let shown = json(&t, &["show", "--id", &ids[1], "--store", &st]);
    assert_eq!(shown["place"]["path"][0]["place"], "HAL", "{shown}");
    assert_eq!(shown["place"]["coordinates"]["latitude"], -51.48, "the site's");
    let no = |args: &[&str], id: &str| {
        let mut a = args.to_vec();
        a.extend_from_slice(&["--store", &st]);
        let (ok, _, err) = asum(&t, &a);
        assert!(!ok && err.contains(id), "{args:?}: {err}");
    };
    no(&["define", "place", "--place", "X", "--place-kind", "site", "--parent", "HAL-B1"], "ASUM1153E");
    no(&["define", "place", "--place", "X", "--place-kind", "site", "--coordinates", "north"], "ASUM1153E");
    no(&["list", "--place", "NOWHERE"], "ASUM1152E");
    no(&["delete", "place", "--place", "HAL"], "ASUM1153E");
    no(&["delete", "place", "--place", "HAL-B1-R2"], "ASUM1153E");
    ok(&t, &["define", "place", "--place", "HAL-B2", "--place-kind", "building", "--parent", "HAL", "--store", &st]);
    let (_, err) = ok(&t, &["delete", "place", "--place", "HAL-B2", "--store", &st]);
    assert!(err.contains("ASUM1149S"), "{err}");
    no(&["delete", "place", "--place", "HAL-B2"], "ASUM1152E");
}
