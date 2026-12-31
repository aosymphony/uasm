//! Register events out: subscriptions and their outbox.
//!
//! A subscription names the events it wants (`created`, `facet-set`,
//! `merged` … or `*`) and where they go: an `http(s)://` URL (a POST of
//! the event, signed when a key is named), `wfen:<command>` (an `aoex`
//! command started with the event in `ASUM_EVENT`) or `file:<path>` (one
//! JSON line per event).
//! Every appended event a subscription wants is queued in the OUTBOX in
//! the same transaction as the change: what is queued has happened, and
//! nothing that was not committed is ever sent. The caller delivers the
//! outbox after the commit: it TAKES one event ([`AsumStore::take_event`]),
//! closes the register, sends, and opens it again for the outcome
//! ([`AsumStore::delivered`], [`AsumStore::undelivered`]) — a receiver may
//! read the register, and a slow one holds nobody up. A taken event is
//! nobody else's for [`TAKEN_MINUTES`]; a sender that died leaves it for the
//! next one after that (an event can arrive twice, it is never lost).
//! What fails stays queued, waits longer after every try
//! ([`Outgoing::wait_after`]), and the later events of its subscription wait
//! behind it, so a receiver gets them in order.
//! Subscriptions and queued events are register documents
//! (`uasm.documents`, kinds `subscription` and `outbox`).

use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use ifas_entity::{AssetId, AssetResult};
use serde::{Deserialize, Serialize};

use crate::events::AssetEvent;
use crate::{AsumError, AsumResult, AsumStore};

const SUBS: &str = "subscription";
const OUTBOX: &str = "outbox";

/// After this many failed tries a queued event is kept, and tried again only
/// by `deliver events`: the changing commands leave it.
pub const MAX_ATTEMPTS: u32 = 10;

/// How long an event that is being sent is left alone by the others.
pub const TAKEN_MINUTES: i64 = 15;

/// One subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub name: String,
    /// The events it wants, by `what`; `*` = every event.
    pub on: Vec<String>,
    /// `http(s)://…`, `wfen:<command>`, `file:<path>`.
    pub to: String,
    /// The environment variable that holds the signing key of an HTTP
    /// target (never the key itself); empty = unsigned.
    #[serde(default)]
    pub secret_env: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined_by: Option<String>,
    pub defined_at: DateTime<Utc>,
}

impl Subscription {
    pub fn wants(&self, what: &str) -> bool {
        self.on.iter().any(|w| w == "*" || w == what)
    }
}

/// One event queued for one subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outgoing {
    /// The outbox key: queued time, asset, sequence, subscription.
    pub key: String,
    pub subscription: String,
    pub to: String,
    #[serde(default)]
    pub secret_env: String,
    /// The asset's id (hex).
    pub asset: String,
    pub event: AssetEvent,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    pub queued_at: DateTime<Utc>,
    /// Being sent, or waiting after a failed try, until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before: Option<DateTime<Utc>>,
    /// `not_before` is a sender's hold, not a wait.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taken: bool,
}

impl Outgoing {
    /// How long the next try waits after `attempts` failed ones: a minute,
    /// doubled every time, at most six hours — ten tries are half a day.
    pub fn wait_after(attempts: u32) -> Duration {
        Duration::minutes(1i64 << attempts.saturating_sub(1).min(9)).min(Duration::hours(6))
    }

    pub fn given_up(&self) -> bool {
        self.attempts >= MAX_ATTEMPTS
    }

    /// What is delivered: the subscription, the asset and the event.
    pub fn body(&self) -> serde_json::Value {
        serde_json::json!({ "subscription": self.subscription, "asset": self.asset, "event": self.event })
    }
}

static QUEUED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Did this process queue an event? What it changed is then to be delivered
/// before it ends ([`crate::deliver`]); a change taken back counts too.
pub fn queued() -> bool {
    QUEUED.load(std::sync::atomic::Ordering::Relaxed)
}

fn is_name(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Is `to` a target a subscription may name?
pub fn check_target(to: &str) -> Result<(), String> {
    let t = to.trim();
    if let Some(rest) = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")) {
        if rest.is_empty() {
            return Err(format!("{to}: the URL names no host"));
        }
        return Ok(());
    }
    if let Some(cmd) = t.strip_prefix("wfen:") {
        if cmd.split_whitespace().next().is_none() {
            return Err(format!("{to}: name the command after `wfen:`"));
        }
        return Ok(());
    }
    if let Some(p) = t.strip_prefix("file:") {
        if !p.starts_with('/') {
            return Err(format!("{to}: a file target is an absolute path"));
        }
        return Ok(());
    }
    Err(format!("{to}: a target is http(s)://…, wfen:<command> or file:<absolute path>"))
}

impl AsumStore {
    /// Define (or redefine) a subscription.
    pub fn define_subscription(&self, name: &str, on: Vec<String>, to: &str, secret_env: &str) -> AsumResult<(Subscription, bool)> {
        let name = name.trim();
        if !is_name(name) {
            return Err(AsumError::Refused(format!("{name:?} is no subscription name (letters, digits, - and _)")));
        }
        let on: Vec<String> = on.iter().map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
        if on.is_empty() {
            return Err(AsumError::Refused("name the events it wants (--on created,facet-set … or *)".into()));
        }
        if let Some(bad) = on.iter().find(|w| *w != "*" && !w.chars().all(|c| c.is_ascii_lowercase() || c == '-')) {
            return Err(AsumError::Refused(format!("{bad} is no event name")));
        }
        check_target(to).map_err(AsumError::Refused)?;
        let secret_env = secret_env.trim();
        if !secret_env.is_empty() && !secret_env.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            return Err(AsumError::Refused(format!("{secret_env} is no environment variable name")));
        }
        let existed = self.document::<Subscription>(SUBS, name)?.is_some();
        let s = Subscription {
            name: name.to_string(),
            on,
            to: to.trim().to_string(),
            secret_env: secret_env.to_string(),
            defined_by: self.writer.lock().by.clone(),
            defined_at: Utc::now(),
        };
        self.put_document(SUBS, name, &s)?;
        Ok((s, existed))
    }

    pub fn subscriptions(&self) -> AssetResult<Vec<Subscription>> {
        self.documents_of(SUBS)
    }

    /// Delete a subscription and what is still queued for it; false when
    /// there is none.
    pub fn delete_subscription(&self, name: &str) -> AsumResult<bool> {
        self.staged(true, |v| {
            if v.document::<Subscription>(SUBS, name)?.is_none() {
                return Ok(false);
            }
            v.delete_document(SUBS, name)?;
            for o in v.outbox()?.into_iter().filter(|o| o.subscription == name) {
                v.delete_document(OUTBOX, &o.key)?;
            }
            Ok(true)
        })
    }

    /// Queue `ev` of `id` for every subscription that wants it (called by
    /// the event log, inside the writer's transaction).
    pub(crate) fn enqueue(&self, id: &AssetId, ev: &AssetEvent) -> AssetResult<()> {
        let subs = self.subscriptions()?;
        for s in subs.iter().filter(|s| s.wants(&ev.what)) {
            let now = Utc::now();
            let key = format!("{:020}-{}-{:010}-{}", now.timestamp_nanos_opt().unwrap_or(0), id.to_hex(), ev.seq, s.name);
            let o = Outgoing {
                key: key.clone(),
                subscription: s.name.clone(),
                to: s.to.clone(),
                secret_env: s.secret_env.clone(),
                asset: id.to_hex(),
                event: ev.clone(),
                attempts: 0,
                last_error: String::new(),
                queued_at: now,
                not_before: None,
                taken: false,
            };
            self.put_document(OUTBOX, &key, &o)?;
            QUEUED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }

    /// Every queued event, oldest first.
    pub fn outbox(&self) -> AssetResult<Vec<Outgoing>> {
        self.documents_of(OUTBOX)
    }

    /// TAKE THE NEXT EVENT TO SEND: the oldest of each subscription in turn,
    /// none of a subscription in `leave` (one whose receiver just failed).
    /// `all`: a person asks (`deliver events`) — also what waits after a
    /// failed try and what was given up. `None` = nothing to send now.
    pub fn take_event(&self, leave: &BTreeSet<String>, all: bool, now: DateTime<Utc>) -> AsumResult<Option<Outgoing>> {
        self.atomically(|s| {
            let mut leave = leave.clone();
            for mut o in s.outbox()? {
                if leave.contains(&o.subscription) || (!all && o.given_up()) {
                    continue;
                }
                if o.not_before.is_some_and(|t| t > now) && (o.taken || !all) {
                    // the later ones wait behind it
                    leave.insert(o.subscription.clone());
                    continue;
                }
                o.taken = true;
                o.not_before = Some(now + Duration::minutes(TAKEN_MINUTES));
                s.put_document(OUTBOX, &o.key, &o)?;
                // a queued event goes where its subscription points NOW
                if let Some(sub) = s.document::<Subscription>(SUBS, &o.subscription)? {
                    o.to = sub.to;
                    o.secret_env = sub.secret_env;
                }
                return Ok(Some(o));
            }
            Ok(None)
        })
    }

    /// A queued event was delivered: it leaves the outbox.
    pub fn delivered(&self, key: &str) -> AssetResult<()> {
        self.delete_document(OUTBOX, key)
    }

    /// A delivery failed: the try is counted, the reason kept, and the next
    /// try waits.
    pub fn undelivered(&self, key: &str, why: &str) -> AssetResult<()> {
        if let Some(mut o) = self.document::<Outgoing>(OUTBOX, key)? {
            o.attempts += 1;
            o.last_error = why.to_string();
            o.taken = false;
            o.not_before = Some(Utc::now() + Outgoing::wait_after(o.attempts));
            self.put_document(OUTBOX, key, &o)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;

    // tests: subscriptions, define subscription, delete subscription, deliver events

    #[test]
    fn a_subscription_queues_what_it_wants_with_the_change_and_nothing_else() {
        let s = store();
        assert!(s.define_subscription("x", vec![], "file:/tmp/x", "").is_err(), "events are a must");
        assert!(s.define_subscription("x", vec!["created".into()], "ftp://h", "").is_err());
        assert!(s.define_subscription("x", vec!["created".into()], "file:rel", "").is_err());
        assert!(s.define_subscription("x", vec!["Created".into()], "file:/tmp/x", "").is_err());
        assert!(s.define_subscription("x", vec!["created".into()], "https://h/x", "lower").is_err());
        let (sub, existed) = s.define_subscription("new-assets", vec!["created".into(), "merged".into()], "https://hooks.example.com/a", "ASUM_HOOK_KEY").unwrap();
        assert!(!existed && sub.wants("merged") && !sub.wants("facet-set"));
        let a = host("o.example.com", "o");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.set_facet(&id, ifas_entity::FacetKind::Data, serde_json::json!({ "classification": "x" }), ifas_entity::FacetEvidence::new("asum", 1.0)).unwrap();
        let out = s.outbox().unwrap();
        assert_eq!(out.len(), 1, "created, not facet-set: {out:?}");
        assert_eq!((out[0].event.what.as_str(), out[0].asset.as_str()), ("created", id.to_hex().as_str()));
        assert_eq!(out[0].body()["event"]["what"], "created");
        // a dry run queues nothing
        let b = host("dry.example.com", "dry");
        let _ = s.staged(false, |v| Ok(v.put_asset(b)?));
        assert_eq!(s.outbox().unwrap().len(), 1);
        // failure counted, delivery removes
        s.undelivered(&out[0].key, "connection refused").unwrap();
        assert_eq!(s.outbox().unwrap()[0].attempts, 1);
        s.delivered(&out[0].key).unwrap();
        assert!(s.outbox().unwrap().is_empty());
        assert!(s.delete_subscription("new-assets").unwrap());
        assert!(!s.delete_subscription("new-assets").unwrap());
    }

    // tests: deliver events
    #[test]
    fn a_receiver_that_is_down_loses_nothing_and_gets_the_events_in_order() {
        use super::{Outgoing, MAX_ATTEMPTS};
        use chrono::{Duration, Utc};
        use std::collections::BTreeSet;
        let s = store();
        s.define_subscription("hook", vec!["created".into()], "https://h/x", "").unwrap();
        s.put_asset(host("a.example.com", "a")).unwrap();
        s.put_asset(host("b.example.com", "b")).unwrap();
        let none = BTreeSet::new();
        let now = Utc::now();
        let first = s.take_event(&none, false, now).unwrap().unwrap();
        // while it is sent, nobody sends it again, and the second waits behind it
        assert!(s.take_event(&none, false, now).unwrap().is_none());
        assert!(s.take_event(&none, true, now).unwrap().is_none());
        // a sender that died: after the hold it is sent again
        assert_eq!(s.take_event(&none, false, now + Duration::minutes(16)).unwrap().unwrap().key, first.key);
        s.undelivered(&first.key, "connection refused").unwrap();
        // ten commands in the same minute are no ten tries
        for _ in 0..10 {
            assert!(s.take_event(&none, false, Utc::now()).unwrap().is_none());
        }
        assert_eq!(s.outbox().unwrap()[0].attempts, 1);
        // a person asks: now
        assert_eq!(s.take_event(&none, true, Utc::now()).unwrap().unwrap().key, first.key);
        for _ in 1..MAX_ATTEMPTS {
            s.undelivered(&first.key, "connection refused").unwrap();
        }
        assert!(s.outbox().unwrap()[0].given_up());
        // given up: the later ones go on, and it is still there when asked for
        let second = s.take_event(&none, false, Utc::now()).unwrap().unwrap();
        assert_ne!(second.key, first.key);
        s.delivered(&second.key).unwrap();
        assert_eq!(s.take_event(&none, true, Utc::now()).unwrap().unwrap().key, first.key);
        assert_eq!((Outgoing::wait_after(1), Outgoing::wait_after(4)), (Duration::minutes(1), Duration::minutes(8)));
        assert_eq!(Outgoing::wait_after(40), Duration::hours(6));
    }
}
