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
//! outbox after the commit ([`AsumStore::outbox`], [`AsumStore::delivered`],
//! [`AsumStore::undelivered`]); what fails stays queued and is tried again.
//! Subscriptions and queued events are register documents
//! (`uasm.documents`, kinds `subscription` and `outbox`).

use chrono::{DateTime, Utc};
use ifas_entity::{AssetId, AssetResult};
use serde::{Deserialize, Serialize};

use crate::events::AssetEvent;
use crate::{AsumError, AsumResult, AsumStore};

const SUBS: &str = "subscription";
const OUTBOX: &str = "outbox";

/// After this many failed tries a queued event is kept but no longer tried.
pub const MAX_ATTEMPTS: u32 = 10;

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
}

impl Outgoing {
    /// What is delivered: the subscription, the asset and the event.
    pub fn body(&self) -> serde_json::Value {
        serde_json::json!({ "subscription": self.subscription, "asset": self.asset, "event": self.event })
    }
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
            };
            self.put_document(OUTBOX, &key, &o)?;
        }
        Ok(())
    }

    /// Every queued event, oldest first.
    pub fn outbox(&self) -> AssetResult<Vec<Outgoing>> {
        self.documents_of(OUTBOX)
    }

    /// A queued event was delivered: it leaves the outbox.
    pub fn delivered(&self, key: &str) -> AssetResult<()> {
        self.delete_document(OUTBOX, key)
    }

    /// A delivery failed: the try is counted and the reason kept.
    pub fn undelivered(&self, key: &str, why: &str) -> AssetResult<()> {
        if let Some(mut o) = self.document::<Outgoing>(OUTBOX, key)? {
            o.attempts += 1;
            o.last_error = why.to_string();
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
}
