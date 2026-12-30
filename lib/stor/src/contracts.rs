//! Contracts over assets: warranties, leases, support, subscriptions and
//! maintenance — who the other side is, from when to when, how early notice
//! must be given, what it costs, and which assets it covers.
//!
//! A contract is a document of the register; that it COVERS an asset is the
//! asset's record of the discipline [`COVER`] (key = the contract), so the
//! cover follows a merge of the asset. Dates are days.
//!
//! A contract covers the assets of ANOTHER REGISTER too — the physical
//! assets of aspm ([`REGISTERS`]): by REFERENCE, the register's name and
//! the asset's code in it ([`Cover`], a document of its own), never a copy
//! of the asset. What the asset is stays the other register's answer.

use chrono::{Datelike, Months, NaiveDate, Utc};
use ifas_entity::AssetId;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{AsumError, AsumResult, AsumStore};

const KIND: &str = "contract";
/// The record discipline that says a contract covers an asset.
pub const COVER: &str = "contract";
/// The kinds of contract.
pub const KINDS: &[&str] = &["warranty", "lease", "support", "subscription", "maintenance"];
/// The other registers whose assets a contract covers by reference: aspm,
/// the register of the physical assets.
pub const REGISTERS: &[&str] = &["aspm"];
/// The register of this store's own assets, as `--register` names it.
pub const OWN: &str = "asum";
const COVER_KIND: &str = "contract-cover";
/// How often a contract's cost is due.
pub const PERIODS: &[&str] = &["once", "month", "quarter", "year"];

/// One change of a contract, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContractChange {
    pub at: String,
    pub by: String,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contract {
    pub id: String,
    /// [`KINDS`].
    pub kind: String,
    pub supplier: String,
    /// The supplier's own number of it.
    #[serde(default)]
    pub reference: String,
    /// What it covers, e.g. `parts and labour`, `parts only`, `on-site
    /// within 24 hours`; empty = not said.
    #[serde(default)]
    pub coverage: String,
    pub start: NaiveDate,
    /// The last day it runs; none = until it is cancelled.
    #[serde(default)]
    pub end: Option<NaiveDate>,
    /// How many days before the end notice must be given.
    #[serde(default)]
    pub notice_days: u32,
    /// What is due each [`Contract::period`], in cents.
    #[serde(default)]
    pub cost_cents: i64,
    #[serde(default)]
    pub currency: String,
    /// [`PERIODS`].
    pub period: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub cancelled_on: Option<NaiveDate>,
    #[serde(default)]
    pub history: Vec<ContractChange>,
}

/// A contract is told as expiring this many days BEFORE the last day on
/// which notice can be given; told on that day it would be told too late.
pub const LEAD_DAYS: i64 = 30;

impl Contract {
    /// The last day it has effect: the end, or the cancellation if earlier.
    pub fn last_day(&self) -> Option<NaiveDate> {
        match (self.end, self.cancelled_on) {
            (Some(e), Some(c)) => Some(e.min(c)),
            (e, c) => e.or(c),
        }
    }

    /// `planned` | `active` | `expiring` ([`LEAD_DAYS`] before the last day
    /// on which notice can be given: there is still time to decide) | `expired` | `cancelled` (after the day it was cancelled to).
    pub fn state(&self, day: NaiveDate) -> &'static str {
        if self.cancelled_on.is_some_and(|c| day > c) {
            return "cancelled";
        }
        if day < self.start {
            return "planned";
        }
        match self.end {
            Some(e) if day > e => "expired",
            Some(e) if self.cancelled_on.is_none() && (e - day).num_days() <= i64::from(self.notice_days) + LEAD_DAYS => "expiring",
            _ => "active",
        }
    }

    /// In effect on `day`: it covers its assets.
    pub fn in_effect(&self, day: NaiveDate) -> bool {
        matches!(self.state(day), "active" | "expiring")
    }

    /// What fell due up to and including `day`: each period is due on its
    /// first day, `once` on the first day of the contract.
    pub fn due_cents(&self, day: NaiveDate) -> i64 {
        let until = self.last_day().map_or(day, |e| e.min(day));
        if until < self.start {
            return 0;
        }
        let months = match self.period.as_str() {
            "month" => 1,
            "quarter" => 3,
            "year" => 12,
            _ => return self.cost_cents,
        };
        self.cost_cents * i64::from(months_between(self.start, until) / months + 1)
    }
}

/// The whole months from `from` to `to`: a month is full on its day, the
/// last day of a shorter month standing for a later one.
pub fn months_between(from: NaiveDate, to: NaiveDate) -> u32 {
    if to <= from {
        return 0;
    }
    let n = (to.year() - from.year()) * 12 + to.month() as i32 - from.month() as i32;
    let n = n.max(0) as u32;
    match from.checked_add_months(Months::new(n)) {
        Some(d) if d > to => n - 1,
        _ => n,
    }
}

/// THAT A CONTRACT COVERS AN ASSET OF ANOTHER REGISTER: a reference — the
/// register ([`REGISTERS`]) and the asset's code in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cover {
    pub contract: String,
    pub register: String,
    pub asset: String,
    pub since: NaiveDate,
    #[serde(default)]
    pub by: String,
}

fn cover_key(contract: &str, register: &str, asset: &str) -> String {
    format!("{contract}\u{0}{register}\u{0}{asset}")
}

/// A register a contract covers assets of by reference, as it is typed.
pub fn register(s: &str) -> AsumResult<String> {
    let r = s.trim().to_ascii_lowercase();
    if REGISTERS.contains(&r.as_str()) {
        Ok(r)
    } else {
        refused(format!("{s:?} is no register a contract covers by reference — {}", REGISTERS.join(", ")))
    }
}

fn refused<T>(s: impl Into<String>) -> AsumResult<T> {
    Err(AsumError::Refused(s.into()))
}

/// A currency is three letters; kept in capitals.
pub fn currency(s: &str) -> AsumResult<String> {
    let c = s.trim().to_ascii_uppercase();
    if c.len() == 3 && c.chars().all(|x| x.is_ascii_uppercase()) {
        Ok(c)
    } else {
        refused(format!("{s:?} is no currency — three letters, e.g. EUR"))
    }
}

/// An amount in cents: `14000`, `14000.5`, `14000,50`, `14.000,50`,
/// `14,000.50`. A lone mark followed by exactly three digits can be read
/// two ways and is refused. Negative only where the caller allows it.
pub fn amount(s: &str) -> AsumResult<i64> {
    let bad = || AsumError::Refused(format!("{s:?} is no amount — 14000, 14000.50 or 14.000,50"));
    let t = s.trim();
    let (neg, t) = t.strip_prefix('-').map_or((false, t), |x| (true, x));
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') || !t.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(bad());
    }
    let marks: Vec<char> = t.chars().filter(|c| !c.is_ascii_digit()).collect();
    let (whole, frac) = match t.rfind(['.', ',']) {
        None => (t.to_string(), String::new()),
        Some(i) => {
            let last = t.as_bytes()[i] as char;
            let frac = &t[i + 1..];
            let both = marks.iter().any(|m| *m != last);
            let many = marks.iter().filter(|m| **m == last).count() > 1;
            let group = if last == '.' { ',' } else { '.' };
            // is the last mark a thousands mark (1.000.000)?
            let (head, frac) = if many && !both { (t, "") } else { (&t[..i], frac) };
            if many && both || (marks.len() == 1 && frac.len() == 3) || frac.len() > 2 || (!many && frac.is_empty()) {
                return Err(bad());
            }
            let sep = if many { last } else { group };
            let parts: Vec<&str> = head.split(sep).collect();
            if parts.len() > 1 && (parts[0].len() > 3 || parts[1..].iter().any(|p| p.len() != 3)) {
                return Err(bad());
            }
            (parts.concat(), frac.to_string())
        }
    };
    let cents: i64 = format!("{frac:0<2}").parse().map_err(|_| bad())?;
    let w: i64 = whole.parse().map_err(|_| bad())?;
    let v = w.checked_mul(100).and_then(|w| w.checked_add(cents)).ok_or_else(bad)?;
    Ok(if neg { -v } else { v })
}

/// An amount in cents as people read it: `14000.50`.
pub fn show_amount(cents: i64) -> String {
    format!("{}{}.{:02}", if cents < 0 { "-" } else { "" }, cents.abs() / 100, cents.abs() % 100)
}

impl AsumStore {
    fn stamp(&self, what: impl Into<String>) -> ContractChange {
        ContractChange {
            at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            by: self.writer.lock().by.clone().unwrap_or_default(),
            what: what.into(),
        }
    }

    /// A new contract; its id must be free.
    pub fn create_contract(&self, mut c: Contract) -> AsumResult<Contract> {
        c.id = c.id.trim().to_string();
        c.supplier = c.supplier.trim().to_string();
        if c.id.is_empty() || c.supplier.is_empty() {
            return refused("a contract needs an id and a supplier");
        }
        if !KINDS.contains(&c.kind.as_str()) {
            return refused(format!("{:?} is no kind of contract — {}", c.kind, KINDS.join(", ")));
        }
        if !PERIODS.contains(&c.period.as_str()) {
            return refused(format!("{:?} is no period — {}", c.period, PERIODS.join(", ")));
        }
        if c.end.is_some_and(|e| e < c.start) {
            return refused(format!("contract {}: it ends before it starts", c.id));
        }
        if c.notice_days > 0 && c.end.is_none() {
            return refused(format!("contract {}: days of notice need an end", c.id));
        }
        if c.cost_cents < 0 {
            return refused(format!("contract {}: a cost is not negative", c.id));
        }
        if c.cost_cents > 0 || !c.currency.is_empty() {
            c.currency = currency(&c.currency)?;
        }
        self.atomically(|s| {
            if s.document::<Contract>(KIND, &c.id)?.is_some() {
                return refused(format!("contract {} is there already", c.id));
            }
            c.history = vec![s.stamp("created")];
            s.put_document(KIND, &c.id, &c)?;
            Ok(c)
        })
    }

    pub fn contract(&self, id: &str) -> AsumResult<Contract> {
        self.document(KIND, id.trim())?.ok_or_else(|| AsumError::NotFound(format!("contract {}", id.trim())))
    }

    /// Every contract, by its last day (the open-ended ones last), then id.
    pub fn contracts(&self) -> AsumResult<Vec<Contract>> {
        let mut v: Vec<Contract> = self.documents_of(KIND)?;
        v.sort_by(|a, b| (a.last_day().unwrap_or(NaiveDate::MAX), &a.id).cmp(&(b.last_day().unwrap_or(NaiveDate::MAX), &b.id)));
        Ok(v)
    }

    /// Run on to a later `end`, at the same price. Another price is another
    /// contract: what was due at the old one must not change.
    pub fn renew_contract(&self, id: &str, end: NaiveDate) -> AsumResult<Contract> {
        self.atomically(|s| {
            let mut c = s.contract(id)?;
            if c.cancelled_on.is_some() {
                return refused(format!("contract {} is cancelled — create a new one", c.id));
            }
            let Some(old) = c.end else { return refused(format!("contract {} has no end to renew", c.id)) };
            if end <= old {
                return refused(format!("contract {} runs to {old} — the new end must be later", c.id));
            }
            c.end = Some(end);
            c.history.push(s.stamp(format!("renewed from {old} to {end}")));
            s.put_document(KIND, &c.id, &c)?;
            for a in s.covered(&c.id)? {
                s.append_event(&a, "contract-renewed", json!({ "contract": c.id, "end": end }))?;
            }
            Ok(c)
        })
    }

    /// Cancel to the day `on`: its last day in effect.
    pub fn cancel_contract(&self, id: &str, on: NaiveDate, reason: &str) -> AsumResult<Contract> {
        self.atomically(|s| {
            let mut c = s.contract(id)?;
            if let Some(d) = c.cancelled_on {
                return refused(format!("contract {} is cancelled to {d} already", c.id));
            }
            if c.end.is_some_and(|e| on > e) {
                return refused(format!("contract {} ends before {on}", c.id));
            }
            if on < c.start {
                return refused(format!("contract {} starts on {} — a day before it is none to cancel to", c.id, c.start));
            }
            c.cancelled_on = Some(on);
            let why = reason.trim();
            c.history.push(s.stamp(format!("cancelled to {on}{}", if why.is_empty() { String::new() } else { format!(": {why}") })));
            s.put_document(KIND, &c.id, &c)?;
            for a in s.covered(&c.id)? {
                s.append_event(&a, "contract-cancelled", json!({ "contract": c.id, "on": on }))?;
            }
            Ok(c)
        })
    }

    /// Delete a contract entered by mistake: one that covers no asset. A
    /// contract that ran is cancelled, not deleted.
    pub fn delete_contract(&self, id: &str) -> AsumResult<()> {
        self.atomically(|s| {
            let c = s.contract(id)?;
            let n = s.covered(&c.id)?.len() + s.covered_elsewhere(&c.id)?.len();
            if n > 0 {
                return refused(format!("contract {} covers {n} asset(s) — cancel it, or take them out first", c.id));
            }
            Ok(s.delete_document(KIND, &c.id)?)
        })
    }

    /// The assets a contract covers.
    pub fn covered(&self, id: &str) -> AsumResult<Vec<AssetId>> {
        Ok(self.records_of(COVER)?.into_iter().filter(|(_, k, _)| k == id).map(|(a, _, _)| a).collect())
    }

    /// Put an asset under a contract. A contract already over is refused.
    pub fn cover(&self, id: &str, asset: &AssetId, day: NaiveDate) -> AsumResult<()> {
        self.atomically(|s| {
            let c = s.contract(id)?;
            if matches!(c.state(day), "expired" | "cancelled") {
                return refused(format!("contract {} is {}", c.id, c.state(day)));
            }
            if s.record(asset, COVER, &c.id)?.is_some() {
                return refused(format!("contract {} covers the asset already", c.id));
            }
            s.put_record(asset, COVER, &c.id, &json!({ "since": day }))?;
            Ok(s.append_event(asset, "contract-added", json!({ "contract": c.id, "kind": c.kind, "supplier": c.supplier })).map(|_| ())?)
        })
    }

    /// Take an asset out of a contract.
    pub fn uncover(&self, id: &str, asset: &AssetId) -> AsumResult<()> {
        self.atomically(|s| {
            let c = s.contract(id)?;
            if !s.delete_record(asset, COVER, &c.id)? {
                return refused(format!("contract {} does not cover the asset", c.id));
            }
            Ok(s.append_event(asset, "contract-removed", json!({ "contract": c.id })).map(|_| ())?)
        })
    }

    /// The contracts over an asset.
    pub fn contracts_on(&self, asset: &AssetId) -> AsumResult<Vec<Contract>> {
        let mut out = Vec::new();
        for (d, k, _) in self.records_on(asset)? {
            if d == COVER {
                out.push(self.contract(&k)?);
            }
        }
        Ok(out)
    }
}

impl AsumStore {
    /// Put an asset of another register under a contract, by reference.
    /// A contract already over is refused; whether the asset exists is the
    /// caller's question to that register.
    pub fn cover_elsewhere(&self, id: &str, register: &str, asset: &str, day: NaiveDate) -> AsumResult<Cover> {
        let (register, asset) = (self::register(register)?, asset.trim().to_string());
        if asset.is_empty() {
            return refused("the asset's code is empty");
        }
        self.atomically(|s| {
            let c = s.contract(id)?;
            if matches!(c.state(day), "expired" | "cancelled") {
                return refused(format!("contract {} is {}", c.id, c.state(day)));
            }
            let k = cover_key(&c.id, &register, &asset);
            if s.document::<Cover>(COVER_KIND, &k)?.is_some() {
                return refused(format!("contract {} covers {register}:{asset} already", c.id));
            }
            let x = Cover { contract: c.id.clone(), register: register.clone(), asset: asset.clone(), since: day, by: s.writer.lock().by.clone().unwrap_or_default() };
            s.put_document(COVER_KIND, &k, &x)?;
            let mut c = c;
            c.history.push(s.stamp(format!("covers {register}:{asset}")));
            s.put_document(KIND, &c.id, &c)?;
            Ok(x)
        })
    }

    /// Take an asset of another register out of a contract.
    pub fn uncover_elsewhere(&self, id: &str, register: &str, asset: &str) -> AsumResult<()> {
        let register = self::register(register)?;
        self.atomically(|s| {
            let mut c = s.contract(id)?;
            let k = cover_key(&c.id, &register, asset.trim());
            if s.document::<Cover>(COVER_KIND, &k)?.is_none() {
                return refused(format!("contract {} does not cover {register}:{}", c.id, asset.trim()));
            }
            s.delete_document(COVER_KIND, &k)?;
            c.history.push(s.stamp(format!("no longer covers {register}:{}", asset.trim())));
            Ok(s.put_document(KIND, &c.id, &c)?)
        })
    }

    /// The assets of other registers a contract covers, by register, then code.
    pub fn covered_elsewhere(&self, id: &str) -> AsumResult<Vec<Cover>> {
        let id = id.trim();
        let mut v: Vec<Cover> = self.documents_of::<Cover>(COVER_KIND)?.into_iter().filter(|c| c.contract == id).collect();
        v.sort_by(|a, b| (&a.register, &a.asset).cmp(&(&b.register, &b.asset)));
        Ok(v)
    }

    /// The contracts over an asset of another register, by their last day.
    pub fn contracts_elsewhere(&self, register: &str, asset: &str) -> AsumResult<Vec<Contract>> {
        let (register, asset) = (self::register(register)?, asset.trim());
        let mut v = Vec::new();
        for x in self.documents_of::<Cover>(COVER_KIND)? {
            if x.register == register && x.asset == asset {
                v.push(self.contract(&x.contract)?);
            }
        }
        v.sort_by(|a, b| (a.last_day().unwrap_or(NaiveDate::MAX), &a.id).cmp(&(b.last_day().unwrap_or(NaiveDate::MAX), &b.id)));
        Ok(v)
    }

    /// THE WARRANTIES AN ASSET IS UNDER on `day`: the contracts of kind
    /// `warranty` over it that are in effect — of this register
    /// (`register` = [`OWN`], the asset by its id or code as
    /// [`AsumStore::find`] reads it) or of another one, by reference.
    pub fn warranties_on(&self, register: &str, asset: &str, day: NaiveDate) -> AsumResult<Vec<Contract>> {
        let all = if register.trim().eq_ignore_ascii_case(OWN) { self.contracts_on(&self.find(asset)?.id)? } else { self.contracts_elsewhere(register, asset)? };
        Ok(all.into_iter().filter(|c| c.kind == "warranty" && c.in_effect(day)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;

    pub(crate) fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    pub(crate) fn lease(id: &str) -> Contract {
        Contract {
            id: id.into(), kind: "lease".into(), supplier: "Leasing example.org".into(), reference: String::new(), coverage: String::new(),
            start: d("2026-01-31"), end: Some(d("2026-12-30")), notice_days: 60, cost_cents: 10_000, currency: "eur".into(),
            period: "month".into(), owner: "ops".into(), cancelled_on: None, history: vec![],
        }
    }

    #[test]
    fn a_contract_runs_warns_before_its_end_and_is_renewed() {
        let s = store();
        s.set_actor("ann");
        let c = s.create_contract(lease("L-1")).unwrap();
        assert_eq!(c.currency, "EUR");
        assert!(s.create_contract(lease("L-1")).is_err(), "the id is taken");
        // notice can be given until 2026-10-31: told 30 days before that day
        for (day, st) in [("2026-01-30", "planned"), ("2026-01-31", "active"), ("2026-09-30", "active"), ("2026-10-01", "expiring"), ("2026-10-31", "expiring"), ("2026-12-30", "expiring"), ("2026-12-31", "expired")] {
            assert_eq!(c.state(d(day)), st, "{day}");
        }
        assert!(s.renew_contract("L-1", d("2026-12-30")).is_err(), "not later");
        let r = s.renew_contract("L-1", d("2027-12-30")).unwrap();
        assert_eq!((r.state(d("2026-12-31")), r.history.len(), r.history[1].by.as_str()), ("active", 2, "ann"));
        let x = s.cancel_contract("L-1", d("2027-03-31"), "hall closed").unwrap();
        assert_eq!((x.state(d("2027-03-31")), x.state(d("2027-04-01"))), ("active", "cancelled"));
        assert!(s.renew_contract("L-1", d("2028-12-30")).is_err());
        assert!(s.cancel_contract("L-1", d("2027-03-31"), "").is_err(), "once");
    }

    #[test]
    fn what_is_due_is_counted_by_period_and_stops_with_the_contract() {
        let c = Contract { currency: "EUR".into(), ..lease("L") };
        assert_eq!(c.due_cents(d("2026-01-30")), 0);
        assert_eq!(c.due_cents(d("2026-01-31")), 10_000);
        assert_eq!(c.due_cents(d("2026-02-28")), 20_000, "the last day of a shorter month");
        assert_eq!(c.due_cents(d("2026-03-30")), 20_000);
        assert_eq!(c.due_cents(d("2030-01-01")), 110_000, "not after the end");
        assert_eq!(Contract { period: "quarter".into(), ..c.clone() }.due_cents(d("2026-04-30")), 20_000);
        assert_eq!(Contract { period: "once".into(), ..c.clone() }.due_cents(d("2026-11-01")), 10_000);
        assert_eq!(Contract { cancelled_on: Some(d("2026-03-01")), ..c }.due_cents(d("2026-11-01")), 20_000);
    }

    #[test]
    fn wrong_contracts_are_refused() {
        let s = store();
        for c in [
            Contract { kind: "promise".into(), ..lease("X") },
            Contract { period: "week".into(), ..lease("X") },
            Contract { supplier: " ".into(), ..lease("X") },
            Contract { end: Some(d("2025-01-01")), ..lease("X") },
            Contract { end: None, ..lease("X") },
            Contract { currency: "euros".into(), ..lease("X") },
            Contract { cost_cents: -1, ..lease("X") },
        ] {
            assert!(matches!(s.create_contract(c.clone()), Err(AsumError::Refused(_))), "{c:?}");
        }
        assert!(s.contracts().unwrap().is_empty());
        assert!(matches!(s.contract("X"), Err(AsumError::NotFound(_))));
    }

    #[test]
    fn the_cover_follows_a_merge_and_holds_back_a_delete() {
        let s = store();
        let (a, b) = (host("a.example.org", "a"), host("b.example.org", "b"));
        let (ia, ib) = (a.id, b.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        s.create_contract(lease("L-1")).unwrap();
        let day = d("2026-06-01");
        s.cover("L-1", &ib, day).unwrap();
        assert!(s.cover("L-1", &ib, day).is_err(), "covered already");
        assert!(s.cover("L-1", &ia, d("2027-06-01")).is_err(), "expired");
        assert!(s.delete_contract("L-1").is_err());
        s.merge_into(&ia, &ib).unwrap();
        assert_eq!(s.covered("L-1").unwrap(), [ia]);
        assert_eq!(s.contracts_on(&ia).unwrap()[0].id, "L-1");
        s.uncover("L-1", &ia).unwrap();
        assert!(s.uncover("L-1", &ia).is_err());
        s.delete_contract("L-1").unwrap();
        let ev: Vec<String> = s.events(&ia).unwrap().into_iter().map(|e| e.what).collect();
        assert!(ev.contains(&"contract-removed".to_string()), "{ev:?}");
    }

    #[test]
    fn an_amount_is_read_as_it_is_written_and_never_guessed() {
        for (s, c) in [("14000", 1_400_000), ("14000.5", 1_400_050), ("14000,50", 1_400_050), ("14.000,50", 1_400_050), ("14,000.50", 1_400_050), ("1.000.000", 100_000_000), ("0.05", 5), ("-3", -300)] {
            assert_eq!(amount(s).unwrap(), c, "{s}");
        }
        for s in ["", "x", "14.000", "1,2345", "1.00.000", "1.2,3.4", ".5", "5.", "99999999999999999999"] {
            assert!(amount(s).is_err(), "{s}");
        }
        assert_eq!((show_amount(1_400_050), show_amount(-5)), ("14000.50".to_string(), "-0.05".to_string()));
    }

    #[test]
    fn a_contract_covers_a_physical_asset_by_reference() {
        let s = store();
        s.set_actor("ann");
        let w = Contract { kind: "warranty".into(), coverage: "parts and labour".into(), reference: "MK-77".into(), ..lease("W-9") };
        s.create_contract(w).unwrap();
        s.create_contract(lease("L-9")).unwrap();
        let day = d("2026-06-01");
        let x = s.cover_elsewhere("W-9", "ASPM", " PMP-0101 ", day).unwrap();
        assert_eq!((x.register.as_str(), x.asset.as_str(), x.by.as_str()), ("aspm", "PMP-0101", "ann"));
        assert!(s.cover_elsewhere("W-9", "aspm", "PMP-0101", day).is_err(), "covered already");
        assert!(s.cover_elsewhere("W-9", "plnt", "PMP-0101", day).is_err(), "no such register");
        assert!(s.cover_elsewhere("W-9", "aspm", " ", day).is_err(), "no code");
        assert!(s.cover_elsewhere("W-9", "aspm", "PMP-0102", d("2027-06-01")).is_err(), "expired");
        s.cover_elsewhere("L-9", "aspm", "PMP-0101", day).unwrap();
        assert_eq!(s.covered_elsewhere("W-9").unwrap().len(), 1);
        assert_eq!(s.contracts_elsewhere("aspm", "PMP-0101").unwrap().len(), 2);
        let on = s.warranties_on("aspm", "PMP-0101", day).unwrap();
        assert_eq!((on.len(), on[0].id.as_str(), on[0].coverage.as_str()), (1, "W-9", "parts and labour"));
        assert!(s.warranties_on("aspm", "PMP-0101", d("2027-01-01")).unwrap().is_empty(), "over");
        assert!(s.warranties_on("aspm", "PMP-0999", day).unwrap().is_empty());
        assert!(s.delete_contract("W-9").is_err(), "it covers an asset");
        assert!(s.contract("W-9").unwrap().history.iter().any(|h| h.what == "covers aspm:PMP-0101"));
        s.uncover_elsewhere("W-9", "aspm", "PMP-0101").unwrap();
        assert!(s.uncover_elsewhere("W-9", "aspm", "PMP-0101").is_err());
        s.delete_contract("W-9").unwrap();
        assert_eq!(s.contracts_elsewhere("aspm", "PMP-0101").unwrap()[0].id, "L-9");
    }
}
