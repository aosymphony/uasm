//! The register as a table: CSV import and CSV or JSON export.
//!
//! IMPORT — one asset per row, all rows or none. The columns name what a
//! value is (a `--map` renames other headers to these):
//!
//! - `code` — the register code, `namespace:code` or a bare code in the
//!   import's namespace; `serial` with `manufacturer` (else the physical
//!   facet's manufacturer, else `unknown`); `fqdn` — the keys.
//!   A row needs one; the first of code, serial, fqdn is the primary key.
//! - `primary` — which of them is the primary key (`code`, `serial`,
//!   `fqdn`); empty = the first there is.
//! - `name`, `class` (else the import's class), `tags` (`;` between tags).
//! - `<facet>.<key>` — a facet value (`physical.place`,
//!   `data.classification`, `physical.meters.hours`); a value that reads
//!   as JSON (a number, `true`, a list) is taken as JSON.
//! - `attr.<name>` — a class attribute, checked against the class.
//! - an empty cell says nothing; a header that is none of these is
//!   refused unless the map names it (`""` = ignore the column).
//!
//! An asset the register holds under the row's primary key is updated, any
//! other is created; every facet and attribute write is the event the
//! single command would write, with the evidence family `csv` and the
//! source `<file>#<row>`. A refused row refuses the whole import, and the
//! report names every refused row.
//!
//! EXPORT — one row per asset, sorted by id, columns sorted: `id`, the
//! keys, `name`, `class`, `tags`, every facet value the assets hold
//! (evidence aside) and every attribute; the same columns read back in by
//! the import, so an export imported into an empty register exports again
//! the same.

use std::collections::{BTreeMap, BTreeSet};

use ifas_entity::store::AssetStore;
use ifas_entity::{
    Asset, AssetKind, AssetMeta, DiscoverySource, Fabric, FacetEvidence, FacetKind, IdentityKey, ProvenanceRecord,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AsumError, AsumResult, AsumStore};

/// What an import did, or would do, row by row.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub dry_run: bool,
    pub file: String,
    pub rows: usize,
    pub created: usize,
    pub updated: usize,
    pub refused: usize,
    pub results: Vec<RowResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowResult {
    /// 1 = the first row after the header.
    pub row: usize,
    /// `created` · `updated` · `refused`
    pub outcome: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// What one row says.
pub(crate) struct Row {
    pub keys: Vec<IdentityKey>,
    pub name: String,
    pub class: String,
    pub tags: Vec<String>,
    pub facets: BTreeMap<FacetKind, Value>,
    pub attributes: serde_json::Map<String, Value>,
}

/// A cell as a value: JSON when it reads as a number, a bool, a list or an
/// object; text otherwise.
pub fn cell_value(v: &str) -> Value {
    match serde_json::from_str::<Value>(v.trim()) {
        Ok(j) if !j.is_string() && !j.is_null() => j,
        _ => Value::String(v.trim().to_string()),
    }
}

/// A facet cell as its field takes it: the JSON reading where the field
/// takes that (a number, a list), else the text (a serial `12345` stays
/// text).
fn fit(kind: FacetKind, path: &[&str], cell: &str) -> Value {
    let typed = cell_value(cell);
    if typed.is_string() {
        return typed;
    }
    let mut probe = serde_json::json!({});
    set_path(&mut probe, path, typed.clone());
    let mut all = serde_json::json!({});
    all[kind.as_str()] = probe;
    if serde_json::from_value::<ifas_entity::Facets>(all).is_ok() {
        typed
    } else {
        Value::String(cell.trim().to_string())
    }
}

fn set_path(obj: &mut Value, path: &[&str], v: Value) {
    let mut cur = obj;
    for (i, seg) in path.iter().enumerate() {
        if i + 1 == path.len() {
            cur[*seg] = v;
            return;
        }
        if !cur[*seg].is_object() {
            cur[*seg] = serde_json::json!({});
        }
        cur = &mut cur[*seg];
    }
}

/// What a header names, after the map: `None` = ignored.
fn target(header: &str, map: &BTreeMap<String, String>) -> Option<String> {
    match map.get(header) {
        Some(t) if t.trim().is_empty() => None,
        Some(t) => Some(t.trim().to_string()),
        None => Some(header.trim().to_string()),
    }
}

fn parse_row(headers: &[Option<String>], rec: &csv::StringRecord, namespace: &str, class: &str) -> Result<Row, String> {
    let mut r = Row { keys: Vec::new(), name: String::new(), class: class.to_string(), tags: Vec::new(), facets: BTreeMap::new(), attributes: serde_json::Map::new() };
    let (mut code, mut serial, mut maker, mut fqdn, mut primary) = (String::new(), String::new(), String::new(), String::new(), String::new());
    for (i, cell) in rec.iter().enumerate() {
        let Some(Some(t)) = headers.get(i) else { continue };
        let cell = cell.trim();
        if cell.is_empty() {
            continue;
        }
        match t.as_str() {
            "id" | "keys" => {}
            "code" => code = cell.to_string(),
            "serial" => serial = cell.to_string(),
            "manufacturer" => maker = cell.to_string(),
            "fqdn" => fqdn = cell.to_string(),
            "primary" => primary = cell.to_string(),
            "name" => r.name = cell.to_string(),
            "class" => r.class = cell.to_string(),
            "tags" => r.tags = cell.split(';').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
            other => {
                if let Some(a) = other.strip_prefix("attr.") {
                    r.attributes.insert(a.to_string(), cell_value(cell));
                    continue;
                }
                let path: Vec<&str> = other.split('.').collect();
                let Some(kind) = FacetKind::parse(path[0]).filter(|_| path.len() > 1 && path.iter().all(|p| !p.is_empty())) else {
                    return Err(format!("the column {other} is no key, name, class, tags, <facet>.<key> or attr.<name> (a --map renames it)"));
                };
                let v = fit(kind, &path[1..], cell);
                let f = r.facets.entry(kind).or_insert_with(|| serde_json::json!({}));
                set_path(f, &path[1..], v);
            }
        }
    }
    if !code.is_empty() {
        let (ns, c) = match code.split_once(':') {
            Some((ns, c)) if !ns.trim().is_empty() && !c.trim().is_empty() => (ns.trim().to_string(), c.trim().to_string()),
            _ => (namespace.to_string(), code.clone()),
        };
        r.keys.push(IdentityKey::Code { namespace: ns, code: c });
    }
    if !serial.is_empty() {
        let m = if maker.is_empty() { r.facets.get(&FacetKind::Physical).and_then(|p| p.get("manufacturer")).and_then(|v| v.as_str()).unwrap_or("unknown").to_string() } else { maker.clone() };
        r.keys.push(IdentityKey::Serial { manufacturer: m, serial });
    }
    if !fqdn.is_empty() {
        r.keys.push(IdentityKey::Fqdn { name: fqdn });
    }
    if r.keys.is_empty() {
        return Err("no key: a row needs code, serial or fqdn".into());
    }
    if !primary.is_empty() {
        let at = r.keys.iter().position(|k| matches!((primary.as_str(), k), ("code", IdentityKey::Code { .. }) | ("serial", IdentityKey::Serial { .. }) | ("fqdn", IdentityKey::Fqdn { .. })));
        match at {
            Some(i) => {
                let k = r.keys.remove(i);
                r.keys.insert(0, k);
            }
            None => return Err(format!("primary {primary}: the row has no such key")),
        }
    }
    for k in &r.keys {
        k.validate().map_err(|e| format!("the key {}: {e}", k.label()))?;
    }
    if r.class.trim().is_empty() {
        return Err("no class: name it in a class column or by --class".into());
    }
    if r.name.is_empty() {
        r.name = match &r.keys[0] {
            IdentityKey::Code { code, .. } => code.clone(),
            k => k.label(),
        };
    }
    Ok(r)
}

impl AsumStore {
    /// Import the CSV `text` (see the module doc). `commit = false`: a dry
    /// run that checks every row against the register and writes nothing.
    pub fn import_csv(&self, text: &str, file: &str, class: &str, namespace: &str, map: &BTreeMap<String, String>, commit: bool) -> AsumResult<ImportReport> {
        let mut rd = csv::ReaderBuilder::new().flexible(false).from_reader(text.as_bytes());
        let headers: Vec<Option<String>> = rd
            .headers()
            .map_err(|e| AsumError::Source { path: file.into(), reason: e.to_string() })?
            .iter()
            .map(|h| target(h, map))
            .collect();
        let mut rep = ImportReport { dry_run: !commit, file: file.into(), ..Default::default() };
        let mut rows = Vec::new();
        for (i, rec) in rd.records().enumerate() {
            let n = i + 1;
            rep.rows += 1;
            match rec.map_err(|e| e.to_string()).and_then(|rec| parse_row(&headers, &rec, namespace, class)) {
                Ok(r) => rows.push((n, r)),
                Err(why) => rep.results.push(RowResult { row: n, outcome: "refused".into(), id: String::new(), key: String::new(), reason: why }),
            }
        }
        if !rep.results.is_empty() {
            rep.refused = rep.results.len();
            return Ok(rep);
        }
        // every row through the register in one staging view: the first
        // refusal there names its row and nothing is written
        let staged = self.staged(commit, |v| {
            let mut out = Vec::new();
            for (n, r) in &rows {
                out.push(v.import_row(*n, r, "csv", &format!("{file}#{n}")).map_err(|e| (n, e)).map_err(|(n, e)| AsumError::Refused(format!("row {n}: {e}")))?);
            }
            Ok(out)
        });
        match staged {
            Ok(results) => {
                rep.created = results.iter().filter(|r| r.outcome == "created").count();
                rep.updated = results.iter().filter(|r| r.outcome == "updated").count();
                rep.results = results;
            }
            Err(AsumError::Refused(why)) => {
                let row = why.strip_prefix("row ").and_then(|x| x.split(':').next()).and_then(|x| x.parse().ok()).unwrap_or(0);
                rep.refused = 1;
                rep.results = vec![RowResult { row, outcome: "refused".into(), id: String::new(), key: String::new(), reason: why }];
            }
            Err(e) => return Err(e),
        }
        Ok(rep)
    }

    /// One row written: the asset under its primary key updated or created.
    /// `from`: the evidence family; `source`: where the row stands.
    pub(crate) fn import_row(&self, n: usize, r: &Row, from: &str, source: &str) -> AsumResult<RowResult> {
        let primary = r.keys[0].clone();
        let held = self.asset_by_identity(&primary)?;
        let created = held.is_none();
        let id = match held {
            Some(mut a) => {
                let mut changed = false;
                for k in r.keys.iter().skip(1) {
                    if !a.aliases.contains(k) && *k != a.primary_identity {
                        a.add_alias(k.clone());
                        changed = true;
                    }
                }
                if a.name != r.name {
                    a.name = r.name.clone();
                    changed = true;
                }
                for t in &r.tags {
                    changed |= a.tags.insert(t.clone());
                }
                if changed {
                    self.write_asset(&a)?;
                    self.append_event(&a.id, "refreshed", serde_json::json!({ "from": from, "source": source }))?;
                }
                if a.class_code() != r.class {
                    self.set_class_in(&a.id, &r.class)?;
                }
                a.id
            }
            None => {
                let sighting = ProvenanceRecord::new(DiscoverySource::Manual, Fabric::Unknown, 1.0, "asum import");
                let mut a = Asset::new(primary.clone(), AssetKind::Other { category: "asset".into(), kind: r.class.clone() }, r.name.clone(), AssetMeta::Other(Default::default()), sighting);
                a.class = r.class.clone();
                for k in r.keys.iter().skip(1) {
                    a.add_alias(k.clone());
                }
                for t in &r.tags {
                    a.tags.insert(t.clone());
                }
                let id = a.id;
                self.put_asset(a)?;
                id
            }
        };
        for (kind, values) in &r.facets {
            let ev = FacetEvidence::new(from, 1.0).with_source(source.to_string());
            self.set_facet_in(&id, *kind, values.clone(), ev)?;
        }
        if !r.attributes.is_empty() {
            self.set_attributes_in(&id, &r.attributes)?;
        }
        Ok(RowResult { row: n, outcome: if created { "created" } else { "updated" }.into(), id: id.to_hex(), key: primary.label(), reason: String::new() })
    }

    /// The assets as rows of a table: (columns, rows), sorted.
    pub fn table(&self, assets: &[Asset]) -> AsumResult<(Vec<String>, Vec<BTreeMap<String, String>>)> {
        let mut cols: BTreeSet<String> = ["id", "name", "class", "tags"].iter().map(|s| s.to_string()).collect();
        let mut rows = Vec::new();
        let mut sorted: Vec<&Asset> = assets.iter().collect();
        sorted.sort_by(|a, b| a.id.0.cmp(&b.id.0));
        for a in sorted {
            let mut row = BTreeMap::new();
            row.insert("id".to_string(), a.id.to_hex());
            row.insert("name".to_string(), a.name.clone());
            row.insert("class".to_string(), a.class_code());
            let mut tags: Vec<&String> = a.tags.iter().collect();
            tags.sort();
            row.insert("tags".to_string(), tags.into_iter().cloned().collect::<Vec<_>>().join(";"));
            let primary = match &a.primary_identity {
                IdentityKey::Code { .. } => "code",
                IdentityKey::Serial { .. } => "serial",
                IdentityKey::Fqdn { .. } => "fqdn",
                _ => "",
            };
            if !primary.is_empty() {
                row.insert("primary".to_string(), primary.to_string());
            }
            for k in std::iter::once(&a.primary_identity).chain(a.aliases.iter()) {
                let (col, v) = match k {
                    IdentityKey::Code { namespace, code } => ("code", format!("{namespace}:{code}")),
                    // the serial the physical facet names is that facet's: it comes back with it
                    IdentityKey::Serial { serial, .. } if k != &a.primary_identity && a.facets.physical.as_ref().is_some_and(|p| p.serial == *serial) => continue,
                    IdentityKey::Serial { manufacturer, serial } => {
                        row.entry("manufacturer".to_string()).or_insert_with(|| manufacturer.clone());
                        ("serial", serial.clone())
                    }
                    IdentityKey::Fqdn { name } => ("fqdn", name.clone()),
                    _ => continue,
                };
                if !row.contains_key(col) {
                    row.insert(col.to_string(), v);
                }
            }
            let facets = crate::facets::values_only(&a.facets);
            if let Some(o) = facets.as_object() {
                for (f, v) in o {
                    flatten(f, v, &mut row);
                }
            }
            let attrs = self.attributes(&a.id)?;
            if let Some(o) = attrs.as_object() {
                for (k, v) in o {
                    row.insert(format!("attr.{k}"), match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                }
            }
            cols.extend(row.keys().cloned());
            rows.push(row);
        }
        // the key columns lead: `id`, then the keys, then the rest
        let lead = ["id", "primary", "code", "serial", "manufacturer", "fqdn", "name", "class", "tags"];
        let mut out: Vec<String> = lead.iter().filter(|c| cols.contains(**c)).map(|c| c.to_string()).collect();
        out.extend(cols.into_iter().filter(|c| !lead.contains(&c.as_str())));
        Ok((out, rows))
    }

    /// The assets as CSV text (see [`AsumStore::table`]).
    pub fn export_csv(&self, assets: &[Asset]) -> AsumResult<String> {
        let (cols, rows) = self.table(assets)?;
        let mut w = csv::Writer::from_writer(Vec::new());
        let bad = |e: csv::Error| AsumError::Refused(e.to_string());
        w.write_record(&cols).map_err(bad)?;
        for r in &rows {
            w.write_record(cols.iter().map(|c| r.get(c).map(String::as_str).unwrap_or(""))).map_err(bad)?;
        }
        let b = w.into_inner().map_err(|e| AsumError::Refused(e.to_string()))?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
}

/// A facet value as dotted columns; a list (or an empty object) as JSON.
fn flatten(prefix: &str, v: &Value, row: &mut BTreeMap<String, String>) {
    match v {
        Value::Object(o) if !o.is_empty() => {
            for (k, x) in o {
                flatten(&format!("{prefix}.{k}"), x, row);
            }
        }
        Value::Null => {}
        Value::String(s) if s.is_empty() => {}
        Value::Array(a) if a.is_empty() => {}
        Value::Object(_) => {}
        Value::String(s) => {
            row.insert(prefix.to_string(), s.clone());
        }
        other => {
            row.insert(prefix.to_string(), other.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classes::Attribute;
    use crate::testutil::*;

    const CSV: &str = "code,name,class,physical.manufacturer,physical.place,physical.meters.hours,physical.serial,attr.udi,tags\n\
PMP-1,Pump 1,infusion-pump,B. Braun,ward 3,120,40711,U-1,icu;rental\n\
PMP-2,Pump 2,infusion-pump,B. Braun,ward 4,,,U-2,\n";

    fn with_class() -> AsumStore {
        let s = store();
        s.define_class("infusion-pump", "Infusion pump", vec![FacetKind::Physical], vec![Attribute::parse("udi:text:required").unwrap()]).unwrap();
        s
    }

    // tests: import assets

    #[test]
    fn an_import_is_all_or_nothing_and_a_dry_run_writes_nothing() {
        let s = with_class();
        let none = BTreeMap::new();
        let dry = s.import_csv(CSV, "pumps.csv", "", "asum", &none, false).unwrap();
        assert_eq!((dry.rows, dry.created, dry.refused), (2, 2, 0), "{dry:?}");
        assert_eq!(s.all_assets().unwrap().len(), 0, "a dry run writes nothing");
        let r = s.import_csv(CSV, "pumps.csv", "", "asum", &none, true).unwrap();
        assert_eq!(r.created, 2);
        let p1 = s.by_code("asum", "PMP-1").unwrap().unwrap();
        assert_eq!(p1.facets.physical.as_ref().unwrap().place, "ward 3");
        assert_eq!(p1.facets.physical.as_ref().unwrap().meters.get("hours"), Some(&120.0));
        assert_eq!(p1.facets.physical.as_ref().unwrap().serial, "40711", "a serial that reads as a number stays text");
        assert!(p1.tags.contains("icu"));
        assert_eq!(s.attributes(&p1.id).unwrap()["udi"], "U-1");
        assert_eq!(p1.facets.physical.as_ref().unwrap().evidence[0].source, "pumps.csv#1");
        // again: updated, nothing new
        let again = s.import_csv(CSV, "pumps.csv", "", "asum", &none, true).unwrap();
        assert_eq!((again.created, again.updated), (0, 2));
        // one bad row refuses all: an unknown column, a bad value, a row without a key
        let bad = "code,name,colour\nX-1,x,red\n";
        let r = s.import_csv(bad, "bad.csv", "infusion-pump", "asum", &none, true).unwrap();
        assert_eq!(r.refused, 1);
        assert!(s.by_code("asum", "X-1").unwrap().is_none());
        let mut map = BTreeMap::new();
        map.insert("colour".to_string(), String::new());
        assert_eq!(s.import_csv(bad, "bad.csv", "infusion-pump", "asum", &map, false).unwrap().refused, 0, "a mapped-away column is ignored");
        let bad_value = "code,physical.mass_kg,attr.udi\nY-1,heavy,U\nY-2,3,U\n";
        let r = s.import_csv(bad_value, "b.csv", "infusion-pump", "asum", &none, true).unwrap();
        assert_eq!((r.refused, r.results[0].row), (1, 1), "{r:?}");
        assert!(s.by_code("asum", "Y-2").unwrap().is_none(), "nothing of the import");
        assert_eq!(s.import_csv("name\nz\n", "k.csv", "pump", "asum", &none, true).unwrap().refused, 1, "a row without a key");
    }

    // tests: export assets, import assets

    #[test]
    fn an_export_imported_into_an_empty_register_exports_the_same() {
        let s = with_class();
        s.import_csv(CSV, "pumps.csv", "", "asum", &BTreeMap::new(), true).unwrap();
        let out = s.export_csv(&s.all_assets().unwrap()).unwrap();
        assert!(out.starts_with("id,primary,code,"), "{out}");
        let t = with_class();
        let r = t.import_csv(&out, "export.csv", "", "asum", &BTreeMap::new(), true).unwrap();
        assert_eq!((r.created, r.refused), (2, 0), "{r:?}");
        assert_eq!(t.export_csv(&t.all_assets().unwrap()).unwrap(), out);
    }
}
