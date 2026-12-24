//! A DRY RUN TYPED AT A SHELL RUNS NOTHING — the hand-over to the workflow
//! engine included. `aoex asum set facet … --dry-run` is no leaf: the
//! router hands the call to the engine (`aoex wfen --file <one-step
//! workflow> workflow run`), which plans it. What keeps the facet unwritten
//! is the LATCH (`AO_DRY_RUN=1`) on that hand-over — or, for a command with
//! a dry run of its own (`merge`), `--dry-run true` on the handed call.
//!
//! The engine here is a STAND-IN that does the worst an engine could: it
//! RUNS every step it is handed, as the engine's step (`AO_WF_STEP=1`), in
//! the environment it was given. So a hand-over that lost the latch — or a
//! leaf that ran under it — writes the store, and the test sees it:
//!
//! * every hand-over of a dry run is latched, or carries `--dry-run true`;
//! * the store answers the same before and after, and no run is journaled;
//! * the same calls without the dry run do change the store (the table
//!   tells a dry run from a real one, and the real path still works).
//!
//! Every change of asum is in the table: `ingest`, `set facet`, `migrate
//! --real true`, `merge --dry-run false`, `define identification-rule`,
//! `set authority`, `delete identification-rule`, `reconcile --dry-run
//! false`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// The stand-in `aoex`: `aoex asum …` is the binary under test; `aoex wfen
/// --file F workflow run` logs the hand-over (the latch it came with, the
/// workflow's name, its step) and runs the step as the engine's step.
const AOEX: &str = r#"#!/bin/sh
fam=$1; shift
case "$fam" in
  asum) exec "$ASUM_BIN" "$@" ;;
  wfen)
    f=
    while [ $# -gt 0 ]; do
      if [ "$1" = --file ]; then f=$2; fi
      shift
    done
    cmd=$(sed -n 's/^  command: "\(.*\)"$/\1/p' "$f" | sed 's/\\"/"/g; s/\\\\/\\/g')
    if [ -z "$cmd" ]; then echo "stand-in engine: no step in $f" >&2; exit 98; fi
    name=$(sed -n 's/^name: //p' "$f")
    printf 'latch=%s name=%s step=%s\n' "${AO_DRY_RUN:-0}" "$name" "$cmd" >> "$HANDOVER_LOG"
    AO_WF_STEP=1 sh -c "$cmd"
    ;;
  *) echo "stand-in aoex: no family $fam" >&2; exit 97 ;;
esac
"#;

struct Estate {
    dir: tempfile::TempDir,
}

impl Estate {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for d in ["bin", "data", "tmp"] {
            std::fs::create_dir_all(dir.path().join(d)).unwrap();
        }
        let aoex = dir.path().join("bin/aoex");
        std::fs::write(&aoex, AOEX).unwrap();
        make_executable(&aoex);
        Estate { dir }
    }

    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn store(&self, name: &str) -> String {
        self.path(name).display().to_string()
    }

    /// `aoex-asum <args>` in the estate: only what `env` adds tells a leaf
    /// from a typed call, a dry run from a real one.
    fn asum(&self, env: &[(&str, &str)], args: &[&str]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_aoex-asum"));
        c.args(args)
            .current_dir(self.dir.path())
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.path("bin").display()))
            // the stand-in IS the router: the one search order (fndn_prim::place::family_bin) asks
            // AOEX_AO_BIN first — a real aoex beside this binary (a shared target) comes before PATH
            .env("AOEX_AO_BIN", self.path("bin/aoex"))
            .env("HOME", self.dir.path())
            .env("USER", "tester")
            .env("AO_DATA", self.path("data"))
            .env("TMPDIR", self.path("tmp"))
            .env("AO_MODE", "human")
            // hermetic: no account plane — every call is admitted
            .env("AO_USERS_FILE", self.path("no-accounts.toml"))
            .env("AO_ROLES_FILE", self.path("no-roles.yaml"))
            // a family's own test of its binary: no workload engine wraps the leaf
            .env("CARGO_MANIFEST_DIR", env!("CARGO_MANIFEST_DIR"))
            .env("ASUM_BIN", env!("CARGO_BIN_EXE_aoex-asum"))
            .env("HANDOVER_LOG", self.path("handover.log"))
            .stdin(Stdio::null());
        for (k, v) in env {
            c.env(k, v);
        }
        c.output().unwrap()
    }

    /// The leaf itself (the compiled selector) — the test's own reads and seeds.
    fn leaf(&self, args: &[&str]) -> String {
        let o = self.asum(&[("ASUM_COMPILED", "1")], args);
        assert!(o.status.success(), "{args:?}: {}{}", text(&o.stdout), text(&o.stderr));
        text(&o.stdout)
    }

    /// What the store holds: its counts, every asset with its facets, and
    /// the estate's rules.
    fn state(&self, store: &str) -> String {
        // a take-in's age moves with the clock, not with the store
        let stats: String = self
            .leaf(&["stats", "--store", store])
            .lines()
            .filter(|l| !l.trim_start().starts_with("\"age_seconds\""))
            .map(|l| format!("{l}\n"))
            .collect();
        format!(
            "{}\n{}\n{}",
            stats,
            self.leaf(&["list", "--store", store]),
            self.leaf(&["list", "identification-rule", "--store", store])
        )
    }

    fn handovers(&self) -> Vec<String> {
        std::fs::read_to_string(self.path("handover.log")).unwrap_or_default().lines().map(str::to_string).collect()
    }

    fn forget_handovers(&self) {
        let _ = std::fs::remove_file(self.path("handover.log"));
    }

    /// The runs the engine's journal holds (`$AO_DATA/wfen/journal`).
    fn journal(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.path("data/wfen/journal"))
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn fixture(f: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../specs/test/cli/fixtures").join(f).display().to_string()
}

/// One change of asum as it is typed, and whether it has a dry run of its own.
struct Change {
    name: &'static str,
    call: Vec<String>,
    /// `merge` declares `--dry-run`; under the latch its call carries
    /// `--dry-run true`. Every other change is the router's dry run.
    own_dry_run: bool,
}

/// A store with a server and a console (`a`), and one where the register
/// and discovery name the same serial (`b`: a group `merge` would unite).
fn changes(e: &Estate) -> Vec<Change> {
    let (a, b, c) = (e.store("a.redb"), e.store("b.redb"), e.store("c.redb"));
    e.leaf(&["ingest", "--store", &a, "--files", &fixture("web-01.json")]);
    for st in [&b, &c] {
        e.leaf(&["migrate", "--from", "aspm", "--source", &fixture("aspm-assets.json"), "--real", "true", "--store", st]);
        e.leaf(&["ingest", "--store", st, "--files", &fixture("ct-console-disc.json")]);
    }
    let list: serde_json::Value = serde_json::from_str(&e.leaf(&["list", "--store", &a])).unwrap();
    let id = list.pointer("/0/id").or_else(|| list.pointer("/assets/0/id")).and_then(|v| v.as_str()).unwrap_or_else(|| panic!("no asset id in {list}")).to_string();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    vec![
        Change { name: "ingest", call: s(&["ingest", "--store", &a, "--files", &fixture("db-01.json")]), own_dry_run: false },
        Change { name: "set facet", call: s(&["set", "facet", "--id", &id[..12], "--facet", "data", "--set", "classification=health", "--store", &a]), own_dry_run: false },
        Change { name: "migrate", call: s(&["migrate", "--from", "aspm", "--source", &fixture("aspm-assets.json"), "--real", "true", "--store", &a]), own_dry_run: false },
        Change { name: "merge", call: s(&["merge", "--dry-run", "false", "--store", &b]), own_dry_run: true },
        Change { name: "define identification-rule", call: s(&["define", "identification-rule", "--name", "nic", "--keys", "mac,name", "--store", &a]), own_dry_run: true },
        Change { name: "set authority", call: s(&["set", "authority", "--facet", "physical.place", "--source", "disc", "--store", &c]), own_dry_run: true },
        Change { name: "delete identification-rule", call: s(&["delete", "identification-rule", "--name", "nic", "--store", &a]), own_dry_run: true },
        Change { name: "reconcile", call: s(&["reconcile", "--dry-run", "false", "--store", &c]), own_dry_run: true },
    ]
}

/// One way a dry run is asked for: the environment added, the flag typed.
type Form<'a> = (&'a [(&'a str, &'a str)], Vec<&'a str>);

fn store_of(c: &Change) -> &str {
    &c.call[c.call.iter().position(|a| a == "--store").unwrap() + 1]
}

#[test]
fn a_typed_dry_run_hands_the_engine_nothing_it_could_run() {
    let e = Estate::new();
    let latch: &[(&str, &str)] = &[("AO_DRY_RUN", "1")];
    for c in changes(&e) {
        // THE DRY RUN, every way it is asked for: the latch (a dry run's
        // step, `aoex wfen … --dry-run`), the flag typed, and the latch
        // with the call saying `--dry-run false` (it never leaves the latch)
        // (`merge --dry-run false` is its real run: only the latch makes it dry)
        let mut forms: Vec<Form> = vec![(latch, vec![])];
        if !c.own_dry_run {
            forms.push((&[], vec!["--dry-run", "true"]));
            forms.push((&[], vec!["--dry-run=true"]));
            forms.push((latch, vec!["--dry-run", "false"]));
            forms.push((latch, vec!["--dry-run=false"]));
        }
        let before = e.state(store_of(&c));
        for (env, flag) in forms {
            let call: Vec<&str> = c.call.iter().map(String::as_str).chain(flag.iter().copied()).collect();
            e.forget_handovers();
            let journal = e.journal();
            let o = e.asum(env, &call);
            let said = format!("{}{}", text(&o.stdout), text(&o.stderr));
            let what = format!("{} {env:?} {flag:?}", c.name);
            assert!(o.status.success(), "{what}: {said}");
            // it WAS handed to the engine (a typed call is no leaf) …
            let handed = e.handovers();
            assert_eq!(handed.len(), 1, "{what}: one hand-over — {handed:?}\n{said}");
            // … latched, or as the command's own dry run
            let h = &handed[0];
            assert!(h.contains(&format!("aoex asum {}", c.name)), "{what}: {h}");
            // THE RUN IS NAMED AFTER THE COMMAND: `asum-set-facet`, not `asum-set`
            assert!(h.contains(&format!(" name=asum-{} step=", c.name.replace(' ', "-"))), "{what}: the hand-over's workflow is not named after the command — {h}");
            if c.own_dry_run {
                assert!(h.contains("--dry-run true") && !h.contains("--dry-run false"), "{what}: the handed call is not its dry run — {h}");
            } else {
                assert!(h.starts_with("latch=1 "), "{what}: handed to the engine without the latch — {h}");
                assert!(!h.contains("--dry-run"), "{what}: the router's flag went to a command that does not take it — {h}");
                // the leaf, run by the stand-in engine under the latch, said so and ran nothing
                assert!(said.contains("DRY RUN") && said.contains("it was not run"), "{what}: {said}");
            }
            // NOTHING CHANGED, nothing journaled
            assert_eq!(e.state(store_of(&c)), before, "{what}: the store changed under a dry run");
            let journaled: Vec<String> = e.journal().into_iter().filter(|r| !journal.contains(r) && !r.contains("-stats-") && !r.contains("-list-")).collect();
            assert!(journaled.is_empty(), "{what}: a dry run journaled {journaled:?}");
        }
        // THE REAL RUN of the same call: handed over without the latch, and the store changes
        e.forget_handovers();
        let o = e.asum(&[], &c.call.iter().map(String::as_str).collect::<Vec<_>>());
        let said = format!("{}{}", text(&o.stdout), text(&o.stderr));
        assert!(o.status.success() && !said.contains("DRY RUN"), "{}: {said}", c.name);
        let handed = e.handovers();
        assert!(handed.len() == 1 && handed[0].starts_with("latch=0 "), "{}: {handed:?}", c.name);
        assert_ne!(e.state(store_of(&c)), before, "{}: the real run changed nothing — the table would prove nothing", c.name);
    }
}

/// MAKE A FILE THIS TEST WROTE RUNNABLE, without "Text file busy": a file
/// written by this process is, for a moment, open for writing in every child
/// another test's thread forks just then (the descriptor is closed at that
/// child's exec, not at its fork) — and running a file someone holds open for
/// writing is ETXTBSY. So the file that is run is a fresh copy a child process
/// (`install`) writes and this process only renames into place: no process of
/// this test ever holds the executable open for writing.
fn make_executable(path: impl AsRef<std::path::Path>) {
    let path = path.as_ref();
    let mut fresh = path.as_os_str().to_owned();
    fresh.push(".fresh");
    let st = std::process::Command::new("install").args(["-m", "755"]).arg(path).arg(&fresh).status().expect("run install");
    assert!(st.success(), "install {} failed", path.display());
    std::fs::rename(&fresh, path).unwrap();
}
