//! What an asset cost and what it is worth.
//!
//! COSTS are entries of the asset: a day, a kind, an amount in one
//! currency; an entry is never changed, a wrong one is balanced by a
//! negative one. A contract's cost counts for the assets it covers, shared
//! evenly among them.
//!
//! The VALUE follows the asset's depreciation plan: straight-line (the same
//! amount every month of its life), or declining (a rate of what is left,
//! each year, going over to the even rest as soon as that is more). It
//! never falls below the residual value, and an asset disposed of is worth
//! nothing.
//!
//! Amounts of different currencies are never added.

use std::collections::BTreeMap;

use chrono::{NaiveDate, Utc};
use asfm_asset::Lifecycle;
use ifas_entity::store::AssetStore;
use ifas_entity::AssetId;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::contracts::{currency, months_between};
use crate::{backend, AsumError, AsumResult, AsumStore};

/// The record discipline of cost entries (key: the day and a counter).
pub const COST: &str = "cost";
/// The record discipline of the plan (key `plan`).
pub const PLAN: &str = "depreciation";
/// The kinds of cost.
pub const KINDS: &[&str] = &["purchase", "installation", "repair", "maintenance", "energy", "service", "disposal", "other"];
/// The depreciation methods.
pub const METHODS: &[&str] = &["straight-line", "declining"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub day: NaiveDate,
    /// [`KINDS`].
    pub kind: String,
    pub cents: i64,
    pub currency: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub by: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// [`METHODS`].
    pub method: String,
    pub cents: i64,
    pub currency: String,
    pub start: NaiveDate,
    pub life_months: u32,
    #[serde(default)]
    pub residual_cents: i64,
    /// The yearly rate of `declining`, in percent.
    #[serde(default)]
    pub rate_percent: f64,
}

impl Plan {
    /// The value on `day`, by whole months.
    pub fn value(&self, day: NaiveDate) -> i64 {
        let m = months_between(self.start, day).min(self.life_months);
        if m == self.life_months {
            return self.residual_cents;
        }
        let spread = (self.cents - self.residual_cents) as f64;
        if self.method != "declining" {
            return self.cents - (spread * f64::from(m) / f64::from(self.life_months)).round() as i64;
        }
        let (mut v, mut left, mut done) = (self.cents as f64, m, 0u32);
        let floor = self.residual_cents as f64;
        while left > 0 {
            let even = (v - floor) * 12.0 / f64::from(self.life_months - done);
            let year = (v * self.rate_percent / 100.0).max(even);
            let n = left.min(12);
            v = (v - year * f64::from(n) / 12.0).max(floor);
            left -= n;
            done += n;
        }
        v.round() as i64
    }
}

/// One asset in the value report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValueRow {
    pub id: String,
    pub name: String,
    pub class: String,
    pub owner: String,
    pub state: String,
    /// What it cost up to the day, its share of contracts included, by
    /// currency, in cents.
    pub cost: BTreeMap<String, i64>,
    /// The contracts' share in it.
    pub contracts: BTreeMap<String, i64>,
    /// The value by its plan, by currency; empty = no plan.
    pub value: BTreeMap<String, i64>,
    /// Disposed of with a value left: what was written off.
    pub written_off: BTreeMap<String, i64>,
}

fn refused<T>(s: impl Into<String>) -> AsumResult<T> {
    Err(AsumError::Refused(s.into()))
}

impl AsumStore {
    /// Add a cost entry to an asset.
    pub fn add_cost(&self, id: &AssetId, mut c: Cost) -> AsumResult<Cost> {
        if !KINDS.contains(&c.kind.as_str()) {
            return refused(format!("{:?} is no kind of cost — {}", c.kind, KINDS.join(", ")));
        }
        if c.cents == 0 {
            return refused("a cost of nothing is no entry");
        }
        c.currency = currency(&c.currency)?;
        c.by = self.writer.lock().by.clone().unwrap_or_default();
        self.atomically(|s| {
            // the instant keeps two entries of one day apart, also after a merge
            let key = format!("{}-{:020}", c.day, Utc::now().timestamp_nanos_opt().unwrap_or_default());
            let v = serde_json::to_value(&c).map_err(backend)?;
            s.put_record(id, COST, &key, &v)?;
            s.append_event(id, "cost-added", v)?;
            Ok(c)
        })
    }

    /// The cost entries of an asset, oldest first.
    pub fn costs(&self, id: &AssetId) -> AsumResult<Vec<Cost>> {
        self.records_on(id)?
            .into_iter()
            .filter(|(d, _, _)| d == COST)
            .map(|(_, _, v)| Ok(serde_json::from_value(v).map_err(backend)?))
            .collect()
    }

    /// Set (or replace) an asset's depreciation plan.
    pub fn set_plan(&self, id: &AssetId, mut p: Plan) -> AsumResult<Plan> {
        if !METHODS.contains(&p.method.as_str()) {
            return refused(format!("{:?} is no method — {}", p.method, METHODS.join(", ")));
        }
        if p.cents <= 0 || p.residual_cents < 0 || p.residual_cents >= p.cents {
            return refused("the cost must be more than the residual value, and neither negative");
        }
        if p.life_months == 0 {
            return refused("a life of no months does not depreciate");
        }
        if p.method == "declining" && !(p.rate_percent > 0.0 && p.rate_percent < 100.0) {
            return refused("declining needs a yearly rate between 0 and 100 percent");
        }
        if p.method != "declining" && p.rate_percent != 0.0 {
            return refused("a rate belongs to the method declining");
        }
        p.currency = currency(&p.currency)?;
        self.atomically(|s| {
            let v = serde_json::to_value(&p).map_err(backend)?;
            s.put_record(id, PLAN, "plan", &v)?;
            s.append_event(id, "depreciation-set", v)?;
            Ok(p)
        })
    }

    pub fn plan(&self, id: &AssetId) -> AsumResult<Option<Plan>> {
        match self.record(id, PLAN, "plan")? {
            Some(v) => Ok(Some(serde_json::from_value(v).map_err(backend)?)),
            None => Ok(None),
        }
    }

    /// What every asset with a cost, a contract or a plan cost up to `day`
    /// and is worth on it, by name.
    pub fn value_report(&self, day: NaiveDate) -> AsumResult<Vec<ValueRow>> {
        // each contract's due amount, shared among the assets it covers
        let mut share: BTreeMap<AssetId, Vec<(String, i64)>> = BTreeMap::new();
        let mut elsewhere: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
        for c in self.contracts()? {
            let due = c.due_cents(day);
            let mut on = self.covered(&c.id)?;
            // an asset covered by reference carries its part as well: as the
            // asset it is here, else in a row of its own (`aspm:PUMP-7`)
            let mut by_reference = Vec::new();
            for x in self.covered_elsewhere(&c.id)? {
                match self.by_code(&x.register, &x.asset)? {
                    Some(a) if on.contains(&a.id) => {}
                    Some(a) => on.push(a.id),
                    None => by_reference.push(format!("{}:{}", x.register, x.asset)),
                }
            }
            let parts = on.len() + by_reference.len();
            if due == 0 || parts == 0 {
                continue;
            }
            let mut part = shares(due, parts).into_iter();
            for (a, cents) in on.iter().zip(part.by_ref()) {
                share.entry(*a).or_default().push((c.currency.clone(), cents));
            }
            for (a, cents) in by_reference.into_iter().zip(part) {
                *elsewhere.entry(a).or_default().entry(c.currency.clone()).or_default() += cents;
            }
        }
        let mut out = Vec::new();
        for a in self.all_assets()? {
            let (costs, plan, shared) = (self.costs(&a.id)?, self.plan(&a.id)?, share.remove(&a.id).unwrap_or_default());
            if costs.is_empty() && plan.is_none() && shared.is_empty() {
                continue;
            }
            let m = self.managed(&a.id)?;
            let mut row = ValueRow {
                id: a.id.to_hex(),
                name: a.name.clone(),
                class: a.class_code(),
                owner: m.as_ref().and_then(|m| m.owner.clone()).unwrap_or_default(),
                state: m.as_ref().map(|m| m.lifecycle).unwrap_or(Lifecycle::Planned).to_string(),
                cost: BTreeMap::new(),
                contracts: BTreeMap::new(),
                value: BTreeMap::new(),
                written_off: BTreeMap::new(),
            };
            for c in costs.iter().filter(|c| c.day <= day) {
                *row.cost.entry(c.currency.clone()).or_default() += c.cents;
            }
            for (cur, cents) in shared {
                *row.cost.entry(cur.clone()).or_default() += cents;
                *row.contracts.entry(cur).or_default() += cents;
            }
            if let Some(p) = plan.filter(|p| p.start <= day) {
                let gone = m.as_ref().is_some_and(|m| m.lifecycle == Lifecycle::Disposed);
                if gone {
                    row.value.insert(p.currency.clone(), 0);
                    row.written_off.insert(p.currency.clone(), p.value(day));
                } else {
                    row.value.insert(p.currency.clone(), p.value(day));
                }
            }
            out.push(row);
        }
        for (code, cost) in elsewhere {
            out.push(ValueRow {
                id: code.clone(),
                name: code,
                class: String::new(),
                owner: String::new(),
                state: String::new(),
                contracts: cost.clone(),
                cost,
                value: BTreeMap::new(),
                written_off: BTreeMap::new(),
            });
        }
        out.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Ok(out)
    }
}

/// `total` cents in `n` parts whose sum is `total`.
fn shares(total: i64, n: usize) -> Vec<i64> {
    let k = n as i64;
    (0..k).map(|i| total / k + i64::from(i < total % k)).collect()
}

/// The sums of a report by currency: (cost, value).
pub fn totals(rows: &[ValueRow]) -> serde_json::Value {
    let mut cost: BTreeMap<&str, i64> = BTreeMap::new();
    let mut value: BTreeMap<&str, i64> = BTreeMap::new();
    for r in rows {
        for (c, v) in &r.cost {
            *cost.entry(c).or_default() += v;
        }
        for (c, v) in &r.value {
            *value.entry(c).or_default() += v;
        }
    }
    json!({ "cost": cost, "value": value })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::Contract;
    use crate::testutil::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn cost(day: &str, kind: &str, cents: i64, cur: &str) -> Cost {
        Cost { day: d(day), kind: kind.into(), cents, currency: cur.into(), note: String::new(), by: String::new() }
    }

    fn plan(method: &str, rate: f64) -> Plan {
        Plan { method: method.into(), cents: 120_000, currency: "EUR".into(), start: d("2024-01-01"), life_months: 60, residual_cents: 0, rate_percent: rate }
    }

    #[test]
    fn straight_line_takes_the_same_every_month_down_to_the_residual_value() {
        let p = plan("straight-line", 0.0);
        assert_eq!(p.value(d("2023-12-31")), 120_000);
        assert_eq!(p.value(d("2024-01-31")), 120_000, "by whole months");
        assert_eq!(p.value(d("2024-02-01")), 118_000);
        assert_eq!(p.value(d("2026-01-01")), 72_000);
        assert_eq!(p.value(d("2040-01-01")), 0);
        assert_eq!(Plan { residual_cents: 20_000, ..p }.value(d("2040-01-01")), 20_000);
    }

    #[test]
    fn declining_goes_over_to_the_even_rest_and_ends_at_the_residual_value() {
        let p = plan("declining", 30.0);
        assert_eq!(p.value(d("2025-01-01")), 84_000);
        assert_eq!(p.value(d("2026-01-01")), 58_800);
        assert_eq!(p.value(d("2027-01-01")), 39_200, "the even rest (1/3) is more than 30 %");
        assert_eq!(p.value(d("2028-01-01")), 19_600);
        assert_eq!(p.value(d("2029-01-01")), 0);
        assert!(p.value(d("2024-07-01")) < 120_000 && p.value(d("2024-07-01")) > 84_000);
    }

    #[test]
    fn the_report_adds_costs_and_contract_shares_and_never_two_currencies() {
        let s = store();
        let ids: Vec<_> = ["a", "b", "c"]
            .iter()
            .map(|n| {
                let a = host(&format!("{n}.example.org"), n);
                let id = a.id;
                s.put_asset(a).unwrap();
                id
            })
            .collect();
        s.add_cost(&ids[0], cost("2026-01-10", "purchase", 100_000, "eur")).unwrap();
        s.add_cost(&ids[0], cost("2026-01-10", "repair", 5_000, "EUR")).unwrap();
        s.add_cost(&ids[0], cost("2026-03-01", "service", 900, "USD")).unwrap();
        s.add_cost(&ids[0], cost("2027-01-01", "energy", 777, "EUR")).unwrap();
        assert!(s.add_cost(&ids[0], cost("2026-01-01", "gift", 1, "EUR")).is_err());
        assert!(s.add_cost(&ids[0], cost("2026-01-01", "other", 0, "EUR")).is_err());
        s.create_contract(Contract {
            id: "M".into(), kind: "maintenance".into(), supplier: "x".into(), reference: String::new(), start: d("2026-01-01"), end: None,
            notice_days: 0, cost_cents: 1_001, currency: "EUR".into(), period: "once".into(), owner: String::new(), cancelled_on: None, history: vec![], coverage: String::new(),
        }).unwrap();
        s.cover("M", &ids[0], d("2026-01-01")).unwrap();
        s.cover("M", &ids[1], d("2026-01-01")).unwrap();
        s.set_plan(&ids[0], plan("straight-line", 0.0)).unwrap();
        let r = s.value_report(d("2026-06-01")).unwrap();
        assert_eq!(r.len(), 2, "c has nothing to tell");
        let (ca, cb) = (r[0].cost["EUR"], r[1].cost["EUR"]);
        assert_eq!(ca + cb, 106_001, "no cent lost in the sharing");
        assert_eq!(r[0].cost["USD"], 900);
        assert_eq!(r[0].value["EUR"], 62_000);
        assert_eq!(totals(&r)["cost"]["EUR"], 106_001);
        assert_eq!(s.costs(&ids[0]).unwrap().len(), 4);
        // an asset of another register under the same contract carries its third
        s.cover_elsewhere("M", "aspm", "PUMP-7", d("2026-01-01")).unwrap();
        let r = s.value_report(d("2026-06-01")).unwrap();
        assert_eq!(r.iter().map(|x| (x.name.as_str(), x.contracts["EUR"])).collect::<Vec<_>>(), [("a", 334), ("aspm:PUMP-7", 333), ("b", 334)]);
        assert_eq!(totals(&r)["cost"]["EUR"], 106_001, "and no cent is lost");
    }

    #[test]
    fn wrong_plans_are_refused_and_entries_follow_a_merge() {
        let s = store();
        let (a, b) = (host("a.example.org", "a"), host("b.example.org", "b"));
        let (ia, ib) = (a.id, b.id);
        s.put_asset(a).unwrap();
        s.put_asset(b).unwrap();
        for p in [
            Plan { method: "magic".into(), ..plan("", 0.0) },
            Plan { life_months: 0, ..plan("straight-line", 0.0) },
            Plan { residual_cents: 120_000, ..plan("straight-line", 0.0) },
            plan("declining", 0.0),
            plan("straight-line", 20.0),
        ] {
            assert!(s.set_plan(&ia, p.clone()).is_err(), "{p:?}");
        }
        s.add_cost(&ia, cost("2026-01-10", "purchase", 1, "EUR")).unwrap();
        s.add_cost(&ib, cost("2026-01-10", "purchase", 2, "EUR")).unwrap();
        s.merge_into(&ia, &ib).unwrap();
        assert_eq!(s.costs(&ia).unwrap().iter().map(|c| c.cents).sum::<i64>(), 3);
    }
}
