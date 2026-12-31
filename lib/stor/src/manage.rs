//! Managing an asset: who answers for it, where it stands in its life, and
//! whether the register agrees with what discovery sees.
//!
//! Discovery puts an asset into the register with a register record in the
//! state `Planned` and no owner: FOUND, and not yet anybody's. A person
//! TAKES IT OVER ([`AsumStore::adopt`]: an owner, and the lifecycle walked
//! along its legal steps to the state it is in), and moves it on
//! ([`AsumStore::transition`]).
//!
//! [`AsumStore::audit`] holds the two sides against each other for every
//! asset of the register, whatever its class:
//!
//! - `unregistered` — discovery sees it and nobody has taken it over;
//! - `not-found` — in use by the register (`Deployed`, `InMaintenance`)
//!   and not seen by discovery within the days asked;
//! - `unexpected` — seen within the days although the register says it is
//!   in stock, retired or disposed of;
//! - `verified` — in use and seen;
//! - `not-checkable` — nothing discovery could see: no sighting, and
//!   neither a compute nor a connectivity facet (a pump, a desk).
//!
//! A SIGHTING is a provenance record of a discovery source; an entry by
//! hand or by a register import (`Manual`) is none.

use chrono::{DateTime, Duration, Utc};
use asfm_asset::{Lifecycle, ManagedAsset};
use ifas_entity::store::AssetStore;
use ifas_entity::{Asset, AssetId, DiscoverySource, FacetKind, IdentityKey};
use asfm_stor_prs::disposal::{Request, Who};
use asfm_stor_prs::{Change, Disposal, RegisterError};
use serde::Serialize;

use crate::{backend, AsumError, AsumResult, AsumStore};

/// The lifecycle states, in their order.
pub const STATES: &[Lifecycle] = &[
    Lifecycle::Planned,
    Lifecycle::Ordered,
    Lifecycle::InStock,
    Lifecycle::Deployed,
    Lifecycle::InMaintenance,
    Lifecycle::Retired,
    Lifecycle::Disposed,
];

/// A state by its name; case, blanks, `-` and `_` do not matter
/// (`in-stock`, `InStock`).
pub fn parse_state(s: &str) -> Option<Lifecycle> {
    let n = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_ascii_lowercase();
    STATES.iter().copied().find(|l| n(&l.to_string()) == n(s))
}

/// Who makes a change: the account, how its name is known (`session`,
/// `service`, `local`, `unchecked`) and the command — the line the
/// register's own trail keeps.
#[derive(Debug, Clone, Copy)]
pub struct Act<'a> {
    pub by: &'a str,
    pub via: &'a str,
    pub command: &'a str,
}

/// One asset in an audit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuditRow {
    pub id: String,
    pub name: String,
    pub class: String,
    pub state: String,
    pub owner: Option<String>,
    /// When discovery last saw it.
    pub last_seen: Option<String>,
    /// `unregistered` | `not-found` | `unexpected` | `verified` |
    /// `not-checkable` | `idle` (registered, not in use, not seen).
    pub finding: &'static str,
}

/// The register against discovery.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Audit {
    pub at: String,
    /// A sighting older than this many days counts as none.
    pub days: u32,
    pub assets: usize,
    pub rows: Vec<AuditRow>,
}

impl Audit {
    pub fn count(&self, finding: &str) -> usize {
        self.rows.iter().filter(|r| r.finding == finding).count()
    }

    /// The rows that need a person: `unregistered`, `not-found`,
    /// `unexpected`.
    pub fn findings(&self) -> Vec<&AuditRow> {
        self.rows.iter().filter(|r| matches!(r.finding, "unregistered" | "not-found" | "unexpected")).collect()
    }
}

/// When a discovery source last saw `a` (an entry by hand is no sighting).
pub fn last_sighting(a: &Asset) -> Option<DateTime<Utc>> {
    a.provenance.iter().filter(|p| p.source != DiscoverySource::Manual).map(|p| p.observed_at).max()
}

/// Seen once, and not within `days` of `now`.
pub fn is_stale(a: &Asset, now: DateTime<Utc>, days: u32) -> bool {
    last_sighting(a).is_some_and(|t| now - t > Duration::days(i64::from(days)))
}

/// A register's no: its rule as a refusal, anything else a store fault.
fn rule(e: RegisterError) -> AsumError {
    match e {
        RegisterError::Disposal(_) | RegisterError::Transition(_) => AsumError::Refused(e.to_string()),
        RegisterError::Unknown(id) => AsumError::NotFound(id.to_hex()),
        e => backend(e).into(),
    }
}

fn finding(a: &Asset, m: Option<&ManagedAsset>, other_register: bool, now: DateTime<Utc>, days: u32) -> &'static str {
    let seen = last_sighting(a);
    let fresh = seen.is_some_and(|t| now - t <= Duration::days(i64::from(days)));
    let state = m.map(|m| m.lifecycle).unwrap_or(Lifecycle::Planned);
    let taken = state != Lifecycle::Planned || m.is_some_and(|m| m.owner.is_some()) || other_register;
    if !taken {
        return if seen.is_some() { "unregistered" } else { "idle" };
    }
    match state {
        Lifecycle::Deployed | Lifecycle::InMaintenance if fresh => "verified",
        Lifecycle::Deployed | Lifecycle::InMaintenance => {
            if seen.is_none() && !a.has_facet(FacetKind::Compute) && !a.has_facet(FacetKind::Connectivity) {
                "not-checkable"
            } else {
                "not-found"
            }
        }
        Lifecycle::InStock | Lifecycle::Retired | Lifecycle::Disposed if fresh => "unexpected",
        _ => "idle",
    }
}

/// The legal steps from one state to another that pass through no end of
/// life (`None`: there is no such way).
fn steps(from: Lifecycle, to: Lifecycle) -> Option<Vec<Lifecycle>> {
    let mut queue = std::collections::VecDeque::from([vec![from]]);
    while let Some(path) = queue.pop_front() {
        let last = path[path.len() - 1];
        if last == to {
            return Some(path[1..].to_vec());
        }
        for n in last.allowed_next() {
            let ends = matches!(n, Lifecycle::Retired | Lifecycle::Disposed);
            if !path.contains(n) && (!ends || *n == to) {
                let mut p = path.clone();
                p.push(*n);
                queue.push_back(p);
            }
        }
    }
    None
}

impl AsumStore {
    /// The asset `key` names: a register code (`aspm:PMP-01`), a serial
    /// (`siemens:CT-4711`), a full domain name, its id or the first eight
    /// or more hex digits of it, or its name when only one asset has it.
    pub fn find(&self, key: &str) -> AsumResult<Asset> {
        let k = key.trim();
        if k.is_empty() {
            return Err(AsumError::NotFound(key.to_string()));
        }
        if let Some((a, b)) = k.split_once(':') {
            if let Some(x) = self.by_code(a, b)? {
                return Ok(x);
            }
            if let Some(x) = self.by_serial(a, b)? {
                return Ok(x);
            }
        }
        if let Some(x) = self.asset_by_identity(&IdentityKey::Fqdn { name: k.into() })? {
            return Ok(x);
        }
        // a whole id is one read, never a look through the register
        if let Some(x) = crate::events::parse_hex_id(k).map(|id| self.read_asset(&id)).transpose()?.flatten() {
            return Ok(x);
        }
        let hex = k.len() >= 8 && k.chars().all(|c| c.is_ascii_hexdigit());
        let want = k.to_ascii_lowercase();
        let mut hits: Vec<Asset> = self
            .all_assets()?
            .into_iter()
            .filter(|a| a.name == k || (hex && a.id.to_hex().starts_with(&want)))
            .collect();
        match hits.len() {
            0 => Err(AsumError::NotFound(k.to_string())),
            1 => Ok(hits.remove(0)),
            n => Err(AsumError::Refused(format!("{k} names {n} assets — give the id"))),
        }
    }

    /// The register record of an asset: its state and its owner.
    pub fn managed(&self, id: &AssetId) -> AsumResult<Option<ManagedAsset>> {
        Ok(self.wait(self.register.get(id)).map_err(backend)?)
    }

    fn trail(&self, id: &AssetId, act: Act, from: Option<Lifecycle>, to: Option<Lifecycle>) -> AsumResult<()> {
        let c = Change {
            at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            by: act.by.into(),
            via: act.via.into(),
            command: act.command.into(),
            from: from.map(|l| l.to_string()),
            to: to.map(|l| l.to_string()),
        };
        Ok(self.wait(self.register.record(id, &c)).map_err(backend)?)
    }

    /// Take an asset over: `owner` answers for it, and its lifecycle is
    /// walked along the legal steps to `to` (an asset discovery found
    /// running is `Deployed`). All or nothing; an `adopted` event.
    pub fn adopt(&self, id: &AssetId, owner: &str, to: Lifecycle, act: Act) -> AsumResult<ManagedAsset> {
        let owner = owner.trim();
        if owner.is_empty() {
            return Err(AsumError::Refused("an asset is taken over by an owner — name one".into()));
        }
        if matches!(to, Lifecycle::Retired | Lifecycle::Disposed) {
            return Err(AsumError::Refused(format!("an asset is not taken over into the state {to}")));
        }
        self.atomically(|s| {
            let a = s.read_asset(id)?.ok_or_else(|| AsumError::NotFound(id.to_hex()))?;
            let mut m = s.managed(id)?.unwrap_or_else(|| ManagedAsset::for_asset(&a));
            let from = m.lifecycle;
            let way = steps(from, to).ok_or_else(|| AsumError::Refused(format!("{}: no way from {from} to {to}", a.name)))?;
            for l in way {
                m.transition_to(l).map_err(|e| AsumError::Refused(e.to_string()))?;
            }
            m.owner = Some(owner.to_string());
            s.wait(s.register.put(&m)).map_err(backend)?;
            s.trail(id, act, Some(from), Some(to))?;
            s.append_event(id, "adopted", serde_json::json!({ "owner": owner, "from": from.to_string(), "to": to.to_string() }))?;
            Ok(m)
        })
    }

    /// Move an asset one legal step on in its life; a `transitioned` event.
    pub fn transition(&self, id: &AssetId, to: Lifecycle, act: Act) -> AsumResult<ManagedAsset> {
        self.atomically(|s| {
            let was = s.managed(id)?.ok_or_else(|| AsumError::NotFound(id.to_hex()))?;
            let from = was.lifecycle;
            let m = s.wait(s.register.transition(id, to)).map_err(|e| AsumError::Refused(format!("{}: {e}", was.name)))?;
            s.trail(id, act, Some(from), Some(to))?;
            s.append_event(id, "transitioned", serde_json::json!({ "from": from.to_string(), "to": to.to_string() }))?;
            Ok(m)
        })
    }

    /// Ask for an asset's disposal (`asfm_stor_prs::disposal`): the proof
    /// that its data is gone, or the reason why it held none. The evidence
    /// is kept in `evidence_dir`. A `disposal-requested` event.
    pub fn request_disposal(&self, id: &AssetId, r: &Request, evidence_dir: &std::path::Path, act: Act) -> AsumResult<Disposal> {
        let at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        self.atomically(|s| {
            let d = s.wait(s.register.request_disposal(id, r, evidence_dir, Who { by: act.by, via: act.via, at: &at })).map_err(rule)?;
            s.trail(id, act, None, None)?;
            s.append_event(id, "disposal-requested", serde_json::to_value(&d).map_err(backend)?)?;
            Ok(d)
        })
    }

    /// Approve (the asset is `Disposed`) or reject a disposal, as a second
    /// person. All or nothing.
    pub fn decide_disposal(&self, id: &AssetId, approve: bool, note: &str, act: Act) -> AsumResult<Disposal> {
        let at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        self.atomically(|s| {
            let from = s.managed(id)?.map(|m| m.lifecycle);
            let (d, m) = s.wait(s.register.decide_disposal(id, approve, note, Who { by: act.by, via: act.via, at: &at })).map_err(rule)?;
            s.trail(id, act, from.filter(|_| approve), Some(m.lifecycle).filter(|_| approve))?;
            let data = serde_json::json!({ "note": d.decision_note });
            s.append_event(id, if approve { "disposed" } else { "disposal-rejected" }, data)?;
            Ok(d)
        })
    }

    /// Every disposal, by the time it was asked for.
    pub fn disposals(&self) -> AsumResult<Vec<Disposal>> {
        Ok(self.wait(self.register.disposals()).map_err(backend)?)
    }

    /// The register against discovery, every asset, by finding and name.
    pub fn audit(&self, now: DateTime<Utc>, days: u32) -> AsumResult<Audit> {
        // an asset another register brought (aspm's, plnt's record) is registered there
        let mut elsewhere = std::collections::BTreeSet::new();
        for d in ["aspm", "plnt"] {
            elsewhere.extend(self.records_of(d)?.into_iter().map(|(id, _, _)| id));
        }
        let mut rows = Vec::new();
        for a in self.all_assets()? {
            let m = self.managed(&a.id)?;
            rows.push(AuditRow {
                id: a.id.to_hex(),
                name: a.name.clone(),
                class: a.class_code(),
                state: m.as_ref().map(|m| m.lifecycle).unwrap_or(Lifecycle::Planned).to_string(),
                owner: m.as_ref().and_then(|m| m.owner.clone()),
                last_seen: last_sighting(&a).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                finding: finding(&a, m.as_ref(), elsewhere.contains(&a.id), now, days),
            });
        }
        rows.sort_by(|a, b| (a.finding, &a.name, &a.id).cmp(&(b.finding, &b.name, &b.id)));
        Ok(Audit { at: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true), days, assets: rows.len(), rows })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::{Fabric, ProvenanceRecord};

    pub(crate) const ACT: Act = Act { by: "ann", via: "session", command: "test" };

    fn by_hand(code: &str) -> Asset {
        let mut a = thing(code);
        a.provenance = vec![ProvenanceRecord::new(DiscoverySource::Manual, Fabric::Unknown, 1.0, "aspm")];
        a
    }

    fn seen_days_ago(mut a: Asset, days: i64) -> Asset {
        let t = Utc::now() - Duration::days(days);
        a.provenance[0].observed_at = t;
        a.first_seen = t;
        a.last_seen = t;
        a
    }

    #[test]
    fn an_asset_is_found_by_every_key_and_an_ambiguous_name_is_refused() {
        let s = store();
        let mut a = host("web.example.com", "web");
        a.add_alias(IdentityKey::Serial { manufacturer: "Dell".into(), serial: "AB-1".into() });
        let id = a.id;
        s.put_asset(a).unwrap();
        s.put_asset(thing("P-1")).unwrap();
        for k in ["web", "WEB.example.com", "dell:ab1", &id.to_hex()[..10], &id.to_hex()] {
            assert_eq!(s.find(k).unwrap().id, id, "{k}");
        }
        assert_eq!(s.find("test:P-1").unwrap().name, "P-1");
        assert!(matches!(s.find("nothing"), Err(AsumError::NotFound(_))));
        assert!(matches!(s.find(" "), Err(AsumError::NotFound(_))));
        s.put_asset(host("web2.example.com", "web")).unwrap();
        assert!(matches!(s.find("web"), Err(AsumError::Refused(_))));
    }

    #[test]
    fn a_found_asset_is_taken_over_along_the_legal_steps() {
        let s = store();
        let a = host("a.example.com", "a");
        let id = a.id;
        s.put_asset(a).unwrap();
        assert!(s.adopt(&id, " ", Lifecycle::Deployed, ACT).is_err(), "an owner is a must");
        assert!(s.adopt(&id, "ops", Lifecycle::Disposed, ACT).is_err());
        let m = s.adopt(&id, "ops", Lifecycle::Deployed, ACT).unwrap();
        assert_eq!((m.lifecycle, m.owner.as_deref()), (Lifecycle::Deployed, Some("ops")));
        // another owner, the state kept
        assert_eq!(s.adopt(&id, "web team", Lifecycle::Deployed, ACT).unwrap().owner.as_deref(), Some("web team"));
        // a step back is none
        assert!(matches!(s.adopt(&id, "ops", Lifecycle::Ordered, ACT), Err(AsumError::Refused(_))));
        assert!(s.transition(&id, Lifecycle::Planned, ACT).is_err());
        assert_eq!(s.transition(&id, Lifecycle::Retired, ACT).unwrap().lifecycle, Lifecycle::Retired);
        let ev: Vec<String> = s.events(&id).unwrap().into_iter().map(|e| e.what).collect();
        assert_eq!(ev, ["created", "adopted", "adopted", "transitioned"]);
        // a new sighting keeps the state and the owner
        s.put_asset(host("a.example.com", "a")).unwrap();
        assert_eq!(s.managed(&id).unwrap().unwrap().lifecycle, Lifecycle::Retired);
    }

    #[test]
    fn a_disposal_needs_two_people_is_written_off_and_follows_a_merge() {
        let t = tempfile::tempdir().unwrap();
        let s = store();
        let a = host("old.example.org", "old");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.adopt(&id, "ops", Lifecycle::Deployed, ACT).unwrap();
        let r = Request { way: "recycled".into(), no_data_reason: "diskless".into(), ..Default::default() };
        assert!(matches!(s.request_disposal(&id, &r, t.path(), ACT), Err(AsumError::Refused(_))), "in use");
        s.transition(&id, Lifecycle::Retired, ACT).unwrap();
        assert!(matches!(s.transition(&id, Lifecycle::Disposed, ACT), Err(AsumError::Refused(_))), "no side door");
        s.request_disposal(&id, &r, t.path(), ACT).unwrap();
        assert!(matches!(s.decide_disposal(&id, true, "", ACT), Err(AsumError::Refused(_))), "the one who asked");
        // found twice: the disposal goes with the asset
        let b = host("old2.example.org", "old2");
        let ib = b.id;
        s.put_asset(b).unwrap();
        s.merge_into(&ib, &id).unwrap();
        s.decide_disposal(&ib, true, "", Act { by: "bob", ..ACT }).unwrap();
        assert_eq!(s.managed(&ib).unwrap().unwrap().lifecycle, Lifecycle::Disposed);
        assert_eq!(s.disposals().unwrap()[0].decided_by, "bob");
        assert_eq!(s.events(&ib).unwrap().last().unwrap().what, "disposed");
    }

    #[test]
    fn the_audit_names_each_side_s_gaps_for_every_class() {
        let s = store();
        let put = |a: Asset| {
            let id = a.id;
            s.put_asset(a).unwrap();
            id
        };
        let _new = put(host("new.example.com", "new"));
        let ok = put(host("ok.example.com", "ok"));
        let lost = put(seen_days_ago(host("lost.example.com", "lost"), 40));
        let ghost = put(host("ghost.example.com", "ghost"));
        let pump = put(by_hand("pump"));
        let wish = put(by_hand("wish"));
        for id in [ok, lost, ghost, pump] {
            s.adopt(&id, "ops", Lifecycle::Deployed, ACT).unwrap();
        }
        s.transition(&ghost, Lifecycle::Retired, ACT).unwrap();
        let a = s.audit(Utc::now(), 30).unwrap();
        let of = |n: &str| a.rows.iter().find(|r| r.name == n).unwrap().finding;
        assert_eq!(of("new"), "unregistered");
        assert_eq!(of("ok"), "verified");
        assert_eq!(of("lost"), "not-found");
        assert_eq!(of("ghost"), "unexpected", "retired, and still answering");
        assert_eq!(of("pump"), "not-checkable");
        assert_eq!(of("wish"), "idle");
        assert_eq!((a.assets, a.findings().len(), a.count("verified")), (6, 3, 1));
        // a longer window finds the lost one again
        assert_eq!(s.audit(Utc::now(), 60).unwrap().findings().len(), 2);
        // an asset another register holds is registered there
        s.put_record(&wish, "aspm", "W", &serde_json::json!({})).unwrap();
        assert_eq!(s.audit(Utc::now(), 30).unwrap().count("unregistered"), 1);
    }

    #[test]
    fn stale_is_judged_by_the_last_sighting_not_by_the_last_event() {
        let now = Utc::now();
        assert!(is_stale(&seen_days_ago(host("o.example.com", "o"), 10), now, 7));
        assert!(!is_stale(&seen_days_ago(host("o.example.com", "o"), 10), now, 30));
        assert!(!is_stale(&by_hand("pump"), now, 1), "never seen by discovery is never stale");
        // re-sighted: no event is written, and it is not stale
        let s = store();
        let a = seen_days_ago(host("r.example.com", "r"), 10);
        let id = a.id;
        s.put_asset(a).unwrap();
        s.put_asset(host("r.example.com", "r")).unwrap();
        assert!(!is_stale(&s.read_asset(&id).unwrap().unwrap(), now, 7));
    }

    #[test]
    fn a_state_is_read_however_it_is_written() {
        assert_eq!(parse_state("in-stock"), Some(Lifecycle::InStock));
        assert_eq!(parse_state("InMaintenance"), Some(Lifecycle::InMaintenance));
        assert_eq!(parse_state("gone"), None);
    }

    #[test]
    fn a_merge_keeps_the_owner_and_the_state_of_the_managed_side() {
        let s = store();
        let (a, b) = (host("m1.example.com", "m1"), host("m2.example.com", "m2"));
        let (ia, ib) = (a.id, b.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        s.adopt(&ib, "ops", Lifecycle::Deployed, ACT).unwrap();
        s.merge_into(&ia, &ib).unwrap();
        let m = s.managed(&ia).unwrap().unwrap();
        assert_eq!((m.asset_id, m.lifecycle, m.owner.as_deref()), (ia, Lifecycle::Deployed, Some("ops")));
    }
}
