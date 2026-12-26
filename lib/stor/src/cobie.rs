//! A COBie HANDOVER INTO THE REGISTER: what the builder hands over of a
//! building — its rooms, its equipment types and every component — as
//! places, models and assets.
//!
//! COBie (Construction Operations Building information exchange, part of the
//! NBIMS-US standard; BS 1192-4 is the British code of practice for it) is a
//! workbook with one sheet per kind of record. One file is one facility.
//!
//! - `Facility` → a building, in a site when `SiteName` names one.
//! - `Floor` → a floor of the building, `Space` → a room of its floor. Their
//!   codes carry the facility: `<facility>/<name>`.
//! - `Type` → a model: `Manufacturer` (a contact's e-mail in COBie: the
//!   `Contact` sheet says its company) and `ModelNumber`, the rest of the row
//!   as its specifications. A type without a manufacturer makes no model.
//! - `Component` → an asset under the key `<namespace>:<facility>/<name>`,
//!   with the serial number as a second key, at its (first) space, of its
//!   type's manufacturer and model. Its class: the map's for the type's name
//!   or category, else the import's.
//! - `InstallationDate`, `WarrantyStartDate`, `TagNumber`, `BarCode` and
//!   `AssetIdentifier` → the attributes `installation_date`,
//!   `warranty_start_date`, `tag_number`, `bar_code`, `asset_identifier`,
//!   those of them the class has.
//! - `n/a` is COBie's empty cell.
//!
//! Not read: Zone, System, Assembly, Connection, Spare, Resource, Job, Impact,
//! Document, Attribute, Coordinate, Issue.
//!
//! All rows or none, as the CSV import: a refused row names its sheet and
//! number, and nothing is written. A file imported again updates what it made.

use std::collections::BTreeMap;

use ifas_entity::{FacetKind, IdentityKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::places::PlaceKind;
use crate::table::{Row, RowResult};
use crate::{AsumError, AsumResult, AsumStore};

/// The sheets the import reads, and whether a file must have them.
pub const SHEETS: [(&str, bool); 6] = [("Contact", false), ("Facility", true), ("Floor", false), ("Space", false), ("Type", false), ("Component", true)];

/// One row of a sheet: its number in the sheet and its cells by the header in
/// lower case.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SheetRow {
    pub row: usize,
    pub cells: BTreeMap<String, String>,
}

impl SheetRow {
    /// A cell; COBie's `n/a` is an empty one.
    fn get(&self, column: &str) -> &str {
        match self.cells.get(column).map(|c| c.trim()) {
            Some(c) if !c.eq_ignore_ascii_case("n/a") => c,
            _ => "",
        }
    }
}

/// The sheets of a file by name (`Facility`, `Component` …).
pub type Workbook = BTreeMap<String, Vec<SheetRow>>;

/// What an import did, or would do.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CobieReport {
    pub dry_run: bool,
    pub file: String,
    pub facility: String,
    pub places: usize,
    pub models: usize,
    /// The components: assets created and updated.
    pub created: usize,
    pub updated: usize,
    pub refused: Vec<Refusal>,
    pub assets: Vec<RowResult>,
}

/// A row that stops the import.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Refusal {
    pub sheet: String,
    pub row: usize,
    pub reason: String,
}

/// The attributes a component's columns become.
const ATTRIBUTES: [(&str, &str); 5] = [
    ("installationdate", "installation_date"),
    ("warrantystartdate", "warranty_start_date"),
    ("tagnumber", "tag_number"),
    ("barcode", "bar_code"),
    ("assetidentifier", "asset_identifier"),
];

/// The columns of a type that are no specification of its model.
const NO_SPECIFICATION: [&str; 7] = ["name", "createdby", "createdon", "manufacturer", "modelnumber", "extsystem", "extobject"];

/// `2024-03-01T00:00:00` → the day.
fn day(v: &str) -> &str {
    match v.get(..10) {
        Some(d) if v.as_bytes().get(10) == Some(&b'T') && chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok() => d,
        _ => v,
    }
}

struct Type {
    manufacturer: String,
    model: String,
    category: String,
    specs: Value,
}

impl AsumStore {
    /// Import a COBie workbook (see the module doc). `classes`: a type's name
    /// or category → the class of its components; `class` for every other.
    /// `commit = false`: a dry run that checks all and writes nothing.
    pub fn import_cobie(&self, book: &Workbook, file: &str, class: &str, namespace: &str, classes: &BTreeMap<String, String>, commit: bool) -> AsumResult<CobieReport> {
        let mut rep = CobieReport { dry_run: !commit, file: file.into(), ..Default::default() };
        let rows = |sheet: &str| book.get(sheet).map(|v| v.as_slice()).unwrap_or_default();
        let bad = |sheet: &str, row: usize, reason: String| Refusal { sheet: sheet.into(), row, reason };

        // ONE facility per file
        let facility = match rows("Facility") {
            [f] if !f.get("name").is_empty() => f,
            [f] => {
                rep.refused.push(bad("Facility", f.row, "the facility has no Name".into()));
                return Ok(rep);
            }
            many => {
                rep.refused.push(bad("Facility", many.get(1).map_or(0, |r| r.row), format!("{} facilities — a COBie file describes one", many.len())));
                return Ok(rep);
            }
        };
        rep.facility = facility.get("name").to_string();
        let within = |name: &str| format!("{}/{name}", rep.facility);

        // what the rows say, every reference looked up before a write
        let mut refused = Vec::new();
        let floors: Vec<&SheetRow> = rows("Floor").iter().filter(|r| !r.get("name").is_empty()).collect();
        let spaces: Vec<&SheetRow> = rows("Space").iter().filter(|r| !r.get("name").is_empty()).collect();
        for s in &spaces {
            let f = s.get("floorname");
            if !f.is_empty() && !floors.iter().any(|r| r.get("name").eq_ignore_ascii_case(f)) {
                refused.push(bad("Space", s.row, format!("the floor {f} is not in the sheet Floor")));
            }
        }
        let company = |contact: &str| -> String {
            rows("Contact").iter().find(|c| !contact.is_empty() && c.get("email").eq_ignore_ascii_case(contact)).map(|c| c.get("company")).filter(|c| !c.is_empty()).unwrap_or(contact).to_string()
        };
        let mut types: BTreeMap<String, Type> = BTreeMap::new();
        for t in rows("Type").iter().filter(|r| !r.get("name").is_empty()) {
            let name = t.get("name");
            let specs: serde_json::Map<String, Value> =
                t.cells.keys().filter(|c| !NO_SPECIFICATION.contains(&c.as_str()) && !t.get(c).is_empty()).map(|c| (c.clone(), crate::table::cell_value(t.get(c)))).collect();
            let model = if t.get("modelnumber").is_empty() { name } else { t.get("modelnumber") };
            let was = types.insert(
                name.to_lowercase(),
                Type { manufacturer: company(t.get("manufacturer")), model: model.into(), category: t.get("category").into(), specs: Value::Object(specs) },
            );
            if was.is_some() {
                refused.push(bad("Type", t.row, format!("a second type {name}")));
            }
        }
        let mut assets: Vec<(usize, Row)> = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        for c in rows("Component") {
            let name = c.get("name");
            if name.is_empty() {
                refused.push(bad("Component", c.row, "the component has no Name".into()));
                continue;
            }
            if !names.insert(name.to_lowercase()) {
                refused.push(bad("Component", c.row, format!("a second component {name}")));
                continue;
            }
            let of = c.get("typename");
            let ty = types.get(&of.to_lowercase());
            if ty.is_none() && !of.is_empty() {
                refused.push(bad("Component", c.row, format!("the type {of} is not in the sheet Type")));
                continue;
            }
            // a component across several spaces is at the first of them
            let space = c.get("space").split(',').next().unwrap_or("").trim();
            let place = match spaces.iter().find(|s| s.get("name").eq_ignore_ascii_case(space)) {
                Some(s) => within(s.get("name")),
                None if space.is_empty() => rep.facility.clone(),
                None => {
                    refused.push(bad("Component", c.row, format!("the space {space} is not in the sheet Space")));
                    continue;
                }
            };
            let cls = [of, ty.map_or("", |t| t.category.as_str())].iter().filter(|k| !k.is_empty()).find_map(|k| classes.get(*k)).map_or(class, |c| c.trim());
            if cls.is_empty() {
                refused.push(bad("Component", c.row, format!("no class for the type {of} ({}): name it in --map or give --class", ty.map_or("no category", |t| &t.category))));
                continue;
            }
            let mut keys = vec![IdentityKey::Code { namespace: namespace.into(), code: within(name) }];
            let mut physical = json!({ "place": place });
            let maker = ty.map_or("", |t| t.manufacturer.as_str());
            if let Some(t) = ty {
                physical["model"] = json!(t.model);
                if !maker.is_empty() {
                    physical["manufacturer"] = json!(maker);
                }
            }
            let serial = c.get("serialnumber");
            if !serial.is_empty() {
                physical["serial"] = json!(serial);
                keys.push(IdentityKey::Serial { manufacturer: if maker.is_empty() { "unknown".into() } else { maker.into() }, serial: serial.into() });
            }
            if let Some(e) = keys.iter().find_map(|k| k.validate().err()) {
                refused.push(bad("Component", c.row, e.to_string()));
                continue;
            }
            let has = self.class(cls)?.map(|c| c.attributes).unwrap_or_default();
            let attributes = ATTRIBUTES
                .iter()
                .filter(|(column, name)| !c.get(column).is_empty() && has.iter().any(|a| a.name == *name))
                .map(|(column, name)| (name.to_string(), Value::String(day(c.get(column)).to_string())))
                .collect();
            let title = if c.get("description").is_empty() { name } else { c.get("description") };
            assets.push((c.row, Row { keys, name: title.into(), class: cls.into(), tags: Vec::new(), facets: BTreeMap::from([(FacetKind::Physical, physical)]), attributes }));
        }
        if !refused.is_empty() {
            rep.refused = refused;
            return Ok(rep);
        }

        // all of it in one staging view; the first refusal there names its row
        let at = |sheet: &str, row: usize| {
            let sheet = sheet.to_string();
            move |e: AsumError| match e {
                AsumError::Refused(why) => AsumError::Refused(format!("{sheet}\u{1f}{row}\u{1f}{why}")),
                e => e,
            }
        };
        let done = self.staged(commit, |v| {
            let mut places = 0;
            // a place that is there keeps its coordinates and its aliases
            let mut place = |code: &str, name: &str, kind: PlaceKind, parent: &str| -> AsumResult<()> {
                let was = v.places()?.0.into_iter().find(|p| p.place.eq_ignore_ascii_case(code));
                let (coordinates, aliases) = was.map_or((None, Vec::new()), |p| (p.coordinates, p.aliases));
                v.define_place(code, name, kind, parent, coordinates, aliases)?;
                places += 1;
                Ok(())
            };
            let site = facility.get("sitename");
            if !site.is_empty() {
                place(site, site, PlaceKind::Site, "").map_err(at("Facility", facility.row))?;
            }
            place(&rep.facility, facility.get("description"), PlaceKind::Building, site).map_err(at("Facility", facility.row))?;
            for f in &floors {
                place(&within(f.get("name")), f.get("description"), PlaceKind::Floor, &rep.facility).map_err(at("Floor", f.row))?;
            }
            for s in &spaces {
                let parent = if s.get("floorname").is_empty() { rep.facility.clone() } else { within(s.get("floorname")) };
                place(&within(s.get("name")), s.get("description"), PlaceKind::Room, &parent).map_err(at("Space", s.row))?;
            }
            let mut models = 0;
            for t in rows("Type") {
                let Some(ty) = types.get(&t.get("name").to_lowercase()).filter(|ty| !ty.manufacturer.is_empty()) else { continue };
                v.define_model(&ty.manufacturer, &ty.model, "", ty.specs.clone(), &format!("{file}#Type:{}", t.row)).map_err(at("Type", t.row))?;
                models += 1;
            }
            let mut out = Vec::new();
            for (n, r) in &assets {
                out.push(v.import_row(*n, r, "cobie", &format!("{file}#Component:{n}")).map_err(at("Component", *n))?);
            }
            Ok((places, models, out))
        });
        match done {
            Ok((places, models, results)) => {
                rep.places = places;
                rep.models = models;
                rep.created = results.iter().filter(|r| r.outcome == "created").count();
                rep.updated = results.iter().filter(|r| r.outcome == "updated").count();
                rep.assets = results;
            }
            Err(AsumError::Refused(why)) => {
                let mut p = why.splitn(3, '\u{1f}');
                rep.refused = vec![match (p.next(), p.next(), p.next()) {
                    (Some(sheet), Some(row), Some(reason)) => bad(sheet, row.parse().unwrap_or(0), reason.into()),
                    _ => bad("", 0, why.clone()),
                }];
            }
            Err(e) => return Err(e),
        }
        Ok(rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;

    fn sheet(head: &str, rows: &[&str]) -> Vec<SheetRow> {
        let head: Vec<String> = head.split('|').map(|h| h.to_lowercase()).collect();
        rows.iter().enumerate().map(|(i, r)| SheetRow { row: i + 2, cells: head.iter().cloned().zip(r.split('|').map(str::to_string)).collect() }).collect()
    }

    fn station() -> Workbook {
        BTreeMap::from([
            ("Contact".to_string(), sheet("Email|Company", &["sales@pumps.example|Example Pumps"])),
            ("Facility".to_string(), sheet("Name|SiteName|Description", &["PS1|Water works|Pumping station"])),
            ("Floor".to_string(), sheet("Name|Description", &["Ground|n/a"])),
            ("Space".to_string(), sheet("Name|FloorName|Description", &["R01|Ground|Pump hall", "R02|Ground|Switch room"])),
            ("Type".to_string(), sheet("Name|Category|Manufacturer|ModelNumber|WarrantyDurationParts", &["Feed pump|23-27 17: Pumps|sales@pumps.example|CR 64|24", "Panel|23-35: Panels|n/a|n/a|n/a"])),
            (
                "Component".to_string(),
                sheet("Name|TypeName|Space|Description|SerialNumber|InstallationDate|TagNumber", &["P-101|Feed pump|R01|Feed pump 1|4711|2026-03-01T00:00:00|T-9", "E-1|Panel|R02,R01|n/a|n/a|n/a|n/a"]),
            ),
        ])
    }

    fn classes() -> BTreeMap<String, String> {
        BTreeMap::from([("23-27 17: Pumps".to_string(), "pump".to_string())])
    }

    // tests: import cobie
    #[test]
    fn a_handover_makes_the_building_its_models_and_its_components() {
        let s = store();
        let dry = s.import_cobie(&station(), "h.xlsx", "electrical-panel", "cobie", &classes(), false).unwrap();
        assert!(dry.dry_run && dry.created == 2 && s.all_assets().unwrap().is_empty() && s.places().unwrap().0.is_empty(), "a dry run writes nothing");
        let r = s.import_cobie(&station(), "h.xlsx", "electrical-panel", "cobie", &classes(), true).unwrap();
        assert_eq!((r.facility.as_str(), r.places, r.models, r.created, r.updated, r.refused.len()), ("PS1", 5, 1, 2, 0, 0));
        let pump = s.asset_by_identity(&IdentityKey::Code { namespace: "cobie".into(), code: "PS1/P-101".into() }).unwrap().unwrap();
        let p = pump.facets.physical.as_ref().unwrap();
        assert_eq!((pump.name.as_str(), pump.class_code().as_str(), p.manufacturer.as_str(), p.model.as_str(), p.serial.as_str(), p.place.as_str()), ("Feed pump 1", "pump", "Example Pumps", "CR 64", "4711", "PS1/R01"));
        let panel = s.asset_by_identity(&IdentityKey::Code { namespace: "cobie".into(), code: "PS1/E-1".into() }).unwrap().unwrap();
        assert_eq!((panel.class_code().as_str(), panel.facets.physical.as_ref().unwrap().place.as_str()), ("electrical-panel", "PS1/R02"), "the first of its spaces");
        let places = s.places().unwrap();
        let hall = places.find("PS1/R01").unwrap();
        assert_eq!(places.path(hall).iter().map(|p| p.place.as_str()).collect::<Vec<_>>(), ["Water works", "PS1", "PS1/Ground", "PS1/R01"]);
        let m = s.models().unwrap();
        assert_eq!((m.len(), m[0].specs["warrantydurationparts"].clone()), (1, json!(24)));
        // again: the same assets, nothing twice
        let again = s.import_cobie(&station(), "h.xlsx", "electrical-panel", "cobie", &classes(), true).unwrap();
        assert_eq!((again.created, again.updated), (0, 2));
        assert_eq!((s.all_assets().unwrap().len(), s.places().unwrap().0.len()), (2, 5));
    }

    // tests: import cobie
    #[test]
    fn a_reference_to_nothing_refuses_the_file_and_names_sheet_and_row() {
        let s = store();
        let mut b = station();
        b.get_mut("Component").unwrap()[0].cells.insert("space".into(), "R99".into());
        b.get_mut("Component").unwrap()[1].cells.insert("typename".into(), "Chiller".into());
        b.get_mut("Space").unwrap()[1].cells.insert("floorname".into(), "Roof".into());
        let r = s.import_cobie(&b, "h.xlsx", "pump", "cobie", &BTreeMap::new(), true).unwrap();
        assert_eq!(r.refused.iter().map(|x| (x.sheet.as_str(), x.row)).collect::<Vec<_>>(), [("Space", 3), ("Component", 2), ("Component", 3)]);
        // no class for a type
        let r = s.import_cobie(&station(), "h.xlsx", "", "cobie", &classes(), true).unwrap();
        assert!(r.refused.len() == 1 && r.refused[0].reason.contains("--map"), "{:?}", r.refused);
        // two facilities
        let mut b = station();
        b.insert("Facility".into(), sheet("Name", &["A", "B"]));
        assert_eq!(s.import_cobie(&b, "h.xlsx", "pump", "cobie", &BTreeMap::new(), true).unwrap().refused[0].row, 3);
        assert!(s.all_assets().unwrap().is_empty() && s.places().unwrap().0.is_empty());
    }

    // tests: import cobie
    #[test]
    fn a_column_becomes_an_attribute_the_class_has() {
        let s = store();
        s.define_class("feed-pump", "Feed pump", vec![], vec![crate::classes::Attribute::parse("tag_number").unwrap()]).unwrap();
        let map = BTreeMap::from([("Feed pump".to_string(), "feed-pump".to_string())]);
        let r = s.import_cobie(&station(), "h.xlsx", "electrical-panel", "cobie", &map, true).unwrap();
        assert!(r.refused.is_empty(), "{:?}", r.refused);
        let pump = s.asset_by_identity(&IdentityKey::Code { namespace: "cobie".into(), code: "PS1/P-101".into() }).unwrap().unwrap();
        assert_eq!(s.attributes(&pump.id).unwrap(), json!({ "tag_number": "T-9" }));
        assert_eq!(day("2026-03-01T00:00:00"), "2026-03-01");
        assert_eq!(day("spring"), "spring");
    }
}
