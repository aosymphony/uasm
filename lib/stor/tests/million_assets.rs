//! THE REGISTER AT A MILLION ASSETS, in one file on a disk: filled in
//! changes of ten thousand, each asset with a name, a code and a serial
//! number. Asked is what a person or a feeder does once it is full: find one
//! asset by each of its keys, change one, see one again, list one class.
//!
//! Ignored in an ordinary run (it takes minutes and gigabytes); how many
//! assets says AO_ASUM_PROOF_ASSETS:
//! `cargo test --release -p asum-lib-stor --test million_assets -- --ignored --nocapture`

use std::time::{Duration, Instant};

use asum_stor::AsumStore;
use ifas_entity::store::AssetStore;
use ifas_entity::{Asset, AssetKind, AssetMeta, ComputeKind, ComputeMeta, DiscoverySource, Fabric, IdentityKey, ProvenanceRecord};

const BATCH: usize = 10_000;

fn seen() -> ProvenanceRecord {
    ProvenanceRecord::new(DiscoverySource::Agent, Fabric::Unknown, 0.9, "proof")
}

fn machine(i: usize) -> Asset {
    let name = format!("host-{i:07}.example.org");
    let mut a = Asset::new(
        IdentityKey::Fqdn { name: name.clone() },
        AssetKind::Compute(ComputeKind::PhysicalHost),
        &name,
        AssetMeta::Compute(ComputeMeta::default()),
        seen(),
    );
    a.add_alias(IdentityKey::Code { namespace: "proof".into(), code: format!("A-{i:07}") });
    a.add_alias(IdentityKey::Serial { manufacturer: "acme".into(), serial: format!("SN{i:07}") });
    a
}

fn memory_mib(what: &str) -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix(what)).and_then(|l| l.trim().trim_end_matches(" kB").trim().parse::<u64>().ok()).unwrap_or(0) / 1024
}

/// The slowest of a hundred, spread over the whole register.
fn slowest(n: usize, mut f: impl FnMut(usize)) -> Duration {
    (0..100)
        .map(|k| {
            let t = Instant::now();
            f((k * 7919 + 13) * (n / 100).max(1) % n);
            t.elapsed()
        })
        .max()
        .unwrap()
}

#[test]
#[ignore = "minutes and gigabytes: run by name"]
fn a_million_assets_are_found_and_changed_like_a_thousand() {
    let n: usize = std::env::var("AO_ASUM_PROOF_ASSETS").ok().and_then(|v| v.parse().ok()).unwrap_or(1_000_000);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("asum.redb");
    let s = AsumStore::open(&path).unwrap();
    let began = Instant::now();
    let mut batches = Vec::new();
    for from in (0..n).step_by(BATCH) {
        let t = Instant::now();
        s.atomically(|v| {
            for i in from..(from + BATCH).min(n) {
                v.put_asset(machine(i))?;
            }
            Ok(())
        })
        .unwrap();
        batches.push(t.elapsed());
    }
    let filled = began.elapsed();
    let mean = |b: &[Duration]| b.iter().sum::<Duration>() / b.len().max(1) as u32;
    let tenth = (batches.len() / 10).max(1);
    let (first, last) = (mean(&batches[..tenth]), mean(&batches[batches.len() - tenth..]));
    println!("{n} assets in {filled:?}; ten thousand: {first:?} at first, {last:?} at the end; file {} MiB, memory {} MiB", std::fs::metadata(&path).unwrap().len() >> 20, memory_mib("VmRSS:"));

    drop(s);
    let t = Instant::now();
    let s = AsumStore::open(&path).unwrap();
    println!("opened in {:?}", t.elapsed());
    let code = slowest(n, |i| assert_eq!(s.by_code("proof", &format!("A-{i:07}")).unwrap().unwrap().name, format!("host-{i:07}.example.org")));
    let serial = slowest(n, |i| assert_eq!(s.by_serial("acme", &format!("SN{i:07}")).unwrap().unwrap().name, format!("host-{i:07}.example.org")));
    let find = slowest(n, |i| assert_eq!(s.find(&format!("host-{i:07}.example.org")).unwrap().name, format!("host-{i:07}.example.org")));
    let id = slowest(n, |i| assert_eq!(s.find(&machine(i).id.to_hex()).unwrap().name, format!("host-{i:07}.example.org")));
    let again = slowest(n, |i| {
        s.put_asset(machine(i)).unwrap();
    });
    println!("slowest of 100: by code {code:?}, by serial number {serial:?}, by name {find:?}, by id {id:?}, seen again {again:?}");
    let t = Instant::now();
    let all = s.all_assets().unwrap();
    println!("the whole register read in {:?}, memory at most {} MiB", t.elapsed(), memory_mib("VmHWM:"));
    assert_eq!(all.len(), n, "an asset seen again is no second one");

    for (what, d) in [("by code", code), ("by serial number", serial), ("by name", find), ("by id", id)] {
        assert!(d < Duration::from_millis(500), "{what}: {d:?}");
    }
    assert!(again < Duration::from_secs(2), "one asset seen again: {again:?}");
    assert!(last < first * 4 + Duration::from_secs(1), "each ten thousand takes longer than those before: {first:?}, then {last:?}");
}
