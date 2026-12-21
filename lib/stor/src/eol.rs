//! END-OF-LIFE DATA the estate brings itself: when a maker stops selling,
//! supporting and patching a device model or a software version. None comes
//! with the product. An import names its FEED — where the data is from —
//! and replaces what the same feed brought before.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AsumError, AsumResult, AsumStore};

const KIND: &str = "eol";
/// What an entry is about.
pub const KINDS: &[&str] = &["hardware", "software"];

/// One entry of a feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// [`KINDS`].
    pub kind: String,
    /// The maker, compared without case.
    pub maker: String,
    /// The model or the product, compared without case; `*` = any run of
    /// characters.
    pub product: String,
    /// The version, by its whole parts: `9` is 9, 9.4 and 9.4.1, not 90.
    /// Empty = every version.
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub end_of_sale: Option<NaiveDate>,
    #[serde(default)]
    pub end_of_support: Option<NaiveDate>,
    #[serde(default)]
    pub end_of_life: Option<NaiveDate>,
}

/// What one import brought.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub name: String,
    pub at: DateTime<Utc>,
    pub by: String,
    pub entries: Vec<Entry>,
}

/// One thing the estate runs, as the report judges it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Thing {
    /// The asset or host it is on.
    pub asset: String,
    pub kind: String,
    pub maker: String,
    pub product: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    #[serde(flatten)]
    pub thing: Thing,
    /// `ended` | `ending` (within the days asked) | `supported` |
    /// `unknown` (no feed has a date for it).
    pub state: String,
    /// The day that decides: the end of support, else the end of life.
    pub ends: Option<NaiveDate>,
    pub end_of_sale: Option<NaiveDate>,
    /// The feed that says so.
    pub feed: String,
}

impl Entry {
    /// The day support ends: no patch and no part after it.
    pub fn ends(&self) -> Option<NaiveDate> {
        self.end_of_support.or(self.end_of_life)
    }

    fn fits(&self, t: &Thing) -> bool {
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        self.kind == t.kind && same(&self.maker, &t.maker) && like(&self.product.trim().to_lowercase(), &t.product.trim().to_lowercase()) && {
            let (w, h): (Vec<&str>, Vec<&str>) = (parts(&self.version), parts(&t.version));
            w.len() <= h.len() && w.iter().zip(&h).all(|(a, b)| a.eq_ignore_ascii_case(b))
        }
    }
}

fn parts(v: &str) -> Vec<&str> {
    v.trim().split(['.', '-', '_']).filter(|p| !p.is_empty()).collect()
}

/// `*` = any run of characters, anchored at both ends.
fn like(pattern: &str, s: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == s,
        Some((head, rest)) => s.strip_prefix(head).is_some_and(|t| t.char_indices().map(|(i, _)| i).chain([t.len()]).any(|i| like(rest, &t[i..]))),
    }
}

/// Read a feed's file: CSV with a header line, or a JSON list. The columns
/// are the fields of [`Entry`].
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let rows: Vec<Entry> = if text.trim_start().starts_with('[') {
        serde_json::from_str(text).map_err(|e| e.to_string())?
    } else {
        let mut lines = text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty());
        let (_, head) = lines.next().ok_or("the file is empty")?;
        let head = cells(head)?;
        lines
            .map(|(n, l)| {
                let row = cells(l).map_err(|e| format!("line {}: {e}", n + 1))?;
                if row.len() != head.len() {
                    return Err(format!("line {}: {} cells, the header has {}", n + 1, row.len(), head.len()));
                }
                let o: serde_json::Map<String, Value> =
                    head.iter().zip(row).filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_ascii_lowercase(), Value::String(v))).collect();
                serde_json::from_value(Value::Object(o)).map_err(|e| format!("line {}: {e}", n + 1))
            })
            .collect::<Result<_, String>>()?
    };
    if rows.is_empty() {
        return Err("no entry in it".into());
    }
    for (i, e) in rows.iter().enumerate() {
        let said = format!("entry {} ({} {})", i + 1, e.maker, e.product);
        if !KINDS.contains(&e.kind.as_str()) {
            return Err(format!("{said}: kind {:?} is not one of {}", e.kind, KINDS.join(", ")));
        }
        if e.maker.trim().is_empty() || e.product.trim().trim_matches('*').is_empty() {
            return Err(format!("{said}: a maker and a product are needed"));
        }
        if e.ends().is_none() && e.end_of_sale.is_none() {
            return Err(format!("{said}: no date in it"));
        }
    }
    Ok(rows)
}

/// The cells of one CSV line: quotes around a cell, two of them for one.
fn cells(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur, mut quoted) = (vec![], String::new(), false);
    let mut it = line.trim_end_matches('\r').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                cur.push('"');
            }
            '"' => quoted = !quoted,
            ',' | ';' if !quoted => out.push(std::mem::take(&mut cur).trim().to_string()),
            c => cur.push(c),
        }
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    out.push(cur.trim().to_string());
    Ok(out)
}

/// Judge what the estate runs by the feeds. Of several entries that fit the
/// one with the most exact version counts, then the earliest end.
pub fn judge(feeds: &[Feed], things: Vec<Thing>, day: NaiveDate, days: u32) -> Vec<Row> {
    let mut rows: Vec<Row> = things
        .into_iter()
        .map(|t| {
            let hit = feeds
                .iter()
                .flat_map(|f| f.entries.iter().map(move |e| (f, e)))
                .filter(|(_, e)| e.fits(&t))
                .min_by_key(|(_, e)| (std::cmp::Reverse(parts(&e.version).len()), e.ends().is_none(), e.ends()));
            let ends = hit.and_then(|(_, e)| e.ends());
            let state = match ends {
                None => "unknown",
                Some(e) if day > e => "ended",
                Some(e) if (e - day).num_days() <= i64::from(days) => "ending",
                Some(_) => "supported",
            };
            Row { state: state.into(), ends, end_of_sale: hit.and_then(|(_, e)| e.end_of_sale), feed: hit.map(|(f, _)| f.name.clone()).unwrap_or_default(), thing: t }
        })
        .collect();
    rows.sort_by(|a, b| (a.ends.is_none(), a.ends, &a.thing.asset, &a.thing.product).cmp(&(b.ends.is_none(), b.ends, &b.thing.asset, &b.thing.product)));
    rows
}

impl AsumStore {
    /// Keep a feed, in place of what it brought before.
    pub fn put_eol_feed(&self, f: &Feed) -> AsumResult<()> {
        if f.name.trim().is_empty() {
            return Err(AsumError::Refused("a feed needs a name: where the data is from".into()));
        }
        Ok(self.put_document(KIND, f.name.trim(), f)?)
    }

    pub fn eol_feeds(&self) -> AsumResult<Vec<Feed>> {
        Ok(self.documents_of(KIND)?)
    }

    /// What the register's assets are and run: the model of their body, the
    /// software their facet names. An asset disposed of is left out.
    pub fn eol_things(&self) -> AsumResult<Vec<Thing>> {
        let mut out = vec![];
        for a in self.all_assets()? {
            if self.managed(&a.id)?.is_some_and(|m| m.lifecycle == asfm_asset::Lifecycle::Disposed) {
                continue;
            }
            if let Some(p) = a.facets.physical.as_ref().filter(|p| !p.model.trim().is_empty()) {
                out.push(Thing { asset: a.name.clone(), kind: "hardware".into(), maker: p.manufacturer.clone(), product: p.model.clone(), version: String::new() });
            }
        }
        Ok(out)
    }
}

/// How many rows of each state.
pub fn counts(rows: &[Row]) -> BTreeMap<String, usize> {
    let mut n: BTreeMap<String, usize> = ["ended", "ending", "supported", "unknown"].iter().map(|s| (s.to_string(), 0)).collect();
    for r in rows {
        *n.entry(r.state.clone()).or_default() += 1;
    }
    n
}

use ifas_entity::store::AssetStore;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::{FacetEvidence, FacetKind};
    use serde_json::json;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn feed(name: &str, text: &str) -> Feed {
        Feed { name: name.into(), at: Utc::now(), by: "t".into(), entries: parse(text).unwrap() }
    }

    fn sw(product: &str, version: &str) -> Thing {
        Thing { asset: "h".into(), kind: "software".into(), maker: "Maker".into(), product: product.into(), version: version.into() }
    }

    const CSV: &str = "kind,maker,product,version,end_of_sale,end_of_support,end_of_life\nsoftware,maker,Base,9,,2030-05-31,\nsoftware,maker,Base,9.4,,2026-04-30,\nhardware,\"Maker, Inc.\",R7*,,2020-01-01,2025-12-31,\n";

    #[test]
    fn the_most_exact_version_decides_and_no_entry_is_unknown_not_supported() {
        let f = [feed("a", CSV)];
        let rows = judge(&f, vec![sw("base", "9.4.1"), sw("Base", "9.5"), sw("Base", "90"), sw("Other", "1")], d("2026-03-01"), 90);
        let by = |v: &str| rows.iter().find(|r| r.thing.version == v).unwrap().state.clone();
        assert_eq!((by("9.4.1"), by("9.5"), by("90"), by("1")), ("ending".into(), "supported".into(), "unknown".into(), "unknown".into()));
        assert_eq!(judge(&f, vec![sw("Base", "9.4")], d("2026-04-30"), 0)[0].state, "ending", "the last day still counts");
        assert_eq!(judge(&f, vec![sw("Base", "9.4")], d("2026-05-01"), 0)[0].state, "ended");
        assert_eq!(counts(&rows)["unknown"], 2);
    }

    #[test]
    fn the_body_of_an_asset_is_judged_by_its_model() {
        let s = store();
        let a = thing("srv");
        let id = a.id;
        s.put_asset(a).unwrap();
        s.set_facet(&id, FacetKind::Physical, json!({"manufacturer": "maker, inc.", "model": "r740"}), FacetEvidence::new("t", 1.0)).unwrap();
        s.put_eol_feed(&feed("makers", CSV)).unwrap();
        let rows = judge(&s.eol_feeds().unwrap(), s.eol_things().unwrap(), d("2026-03-01"), 30);
        assert_eq!((rows.len(), rows[0].state.as_str(), rows[0].feed.as_str()), (1, "ended", "makers"));
        // the same feed again replaces, it does not add
        s.put_eol_feed(&feed("makers", "kind;maker;product;end_of_support\nhardware;other;x;2030-01-01")).unwrap();
        assert_eq!(judge(&s.eol_feeds().unwrap(), s.eol_things().unwrap(), d("2026-03-01"), 30)[0].state, "unknown");
    }

    #[test]
    fn a_file_that_would_be_misread_is_refused_whole() {
        for bad in [
            "",
            "kind,maker,product\nsoftware,m,p",
            "kind,maker,product,end_of_support\nsoftware,m,p,31.12.2030",
            "kind,maker,product,end_of_support\nthing,m,p,2030-12-31",
            "kind,maker,product,end_of_support\nsoftware,m,*,2030-12-31",
            "kind,maker,product,eos\nsoftware,m,p,2030-12-31",
            "kind,maker,product,end_of_support\nsoftware,m,2030-12-31",
            "[]",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parse(r#"[{"kind":"software","maker":"m","product":"p","end_of_life":"2030-12-31"}]"#).unwrap().len(), 1);
    }
}
