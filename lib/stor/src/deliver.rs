//! THE OUTBOX DELIVERED (feature `deliver`): every program that changes the
//! register sends what its change queued, by this one way — asum after its
//! changing commands and on `deliver events`, asim after its own.

use std::collections::BTreeSet;
use std::path::Path;

use crate::subscriptions::Outgoing;
use crate::{AsumResult, AsumStore};

/// What a delivery did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Delivery {
    pub delivered: usize,
    pub failed: usize,
    /// Tried so often that only `deliver events` sends it again.
    pub given_up: usize,
}

/// Send one queued event to its target.
fn send(o: &Outgoing) -> Result<(), String> {
    let body = o.body().to_string();
    let to = o.to.trim();
    if let Some(path) = to.strip_prefix("file:") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| e.to_string())?;
        return writeln!(f, "{body}").map_err(|e| e.to_string());
    }
    if let Some(cmd) = to.strip_prefix("wfen:") {
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let Some((family, rest)) = words.split_first() else { return Err("a wfen: target names no command".into()) };
        // the family's binary by the fleet's one search order (P6 fndn_prim::call)
        return match fndn_prim::call::Call::family_named(family).args(rest.iter().copied()).env("ASUM_EVENT", &body).run() {
            fndn_prim::call::Outcome::Exited(e) if e.success() => Ok(()),
            fndn_prim::call::Outcome::Exited(e) => Err(format!("aoex {cmd} ended with {}", e.status)),
            fndn_prim::call::Outcome::Absent(why) | fndn_prim::call::Outcome::Failed(why) => Err(format!("aoex {cmd}: {why}")),
            fndn_prim::call::Outcome::TimedOut { after, .. } => Err(format!("aoex {cmd} did not end within {after:?}")),
        };
    }
    let mut req = fndn_http::Request::post(to).map_err(|e| e.to_string())?.json_text(body).timeout(std::time::Duration::from_secs(10));
    if !o.secret_env.is_empty() {
        let key = std::env::var(&o.secret_env).map_err(|_| format!("the signing key ${} is not set", o.secret_env))?;
        req = req.auth(fndn_http::Auth::hmac_body("X-AO-Signature", key.into_bytes(), Some("X-AO-Timestamp")));
    }
    let r = fndn_http::Http::blocking().send(req).map_err(|e| e.to_string())?;
    if r.is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", r.status))
    }
}

/// DELIVER THE OUTBOX of the register `s` at `path`. The register is
/// CLOSED while an event is sent: the command a `wfen:` target starts may
/// read it, and a slow receiver holds nobody up. After a failure (`told`) the
/// rest of that subscription waits for the next time. `all`: also what waits
/// or was given up (`deliver events`).
///
/// A register that cannot be opened again ends the delivery and not the
/// command, whose change is done: the event stays, and is sent again when
/// its hold is over.
pub fn deliver(s: AsumStore, path: &Path, all: bool, mut told: impl FnMut(&Outgoing, &str)) -> AsumResult<Delivery> {
    let mut leave = BTreeSet::new();
    let mut d = Delivery::default();
    let mut open = Some(s);
    while let Some(s) = open.take().or_else(|| AsumStore::open(path).ok()) {
        let Some(o) = s.take_event(&leave, all, chrono::Utc::now())? else {
            d.given_up = s.outbox()?.iter().filter(|o| o.given_up()).count();
            break;
        };
        drop(s);
        let sent = send(&o);
        match &sent {
            Ok(()) => d.delivered += 1,
            Err(why) => {
                told(&o, why);
                leave.insert(o.subscription.clone());
                d.failed += 1;
            }
        }
        let Ok(s) = AsumStore::open(path) else { break };
        match sent {
            Ok(()) => s.delivered(&o.key)?,
            Err(why) => s.undelivered(&o.key, &why)?,
        }
        open = Some(s);
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use crate::AsumStore;
    use ifas_entity::store::AssetStore;

    // tests: deliver events
    #[test]
    fn a_change_says_that_it_queued_and_the_delivery_empties_the_outbox() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("asum.redb");
        let out = dir.path().join("events.jsonl");
        let s = AsumStore::open(&path).unwrap();
        s.define_subscription("file", vec!["created".into()], &format!("file:{}", out.display()), "").unwrap();
        s.define_subscription("down", vec!["created".into()], "file:/proc/none/x", "").unwrap();
        s.put_asset(host("a.example.com", "a")).unwrap();
        s.put_asset(host("b.example.com", "b")).unwrap();
        assert!(crate::subscriptions::queued(), "this process queued something");
        let mut failed = Vec::new();
        let d = super::deliver(s, &path, false, |o, _| failed.push(o.subscription.clone())).unwrap();
        assert_eq!((d.delivered, d.failed, d.given_up), (2, 1, 0));
        assert_eq!(failed, ["down"], "after its first failure the rest of it waits");
        assert_eq!(std::fs::read_to_string(&out).unwrap().lines().count(), 2);
        assert_eq!(AsumStore::open(&path).unwrap().outbox().unwrap().len(), 2);
    }
}
