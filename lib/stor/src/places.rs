//! The places: a site, its buildings, floors, rooms and zones, one in the
//! other, for any asset.
//!
//! An asset says where it is in one value, `physical.place`. A place of
//! this hierarchy is what that value names: by its code or by an alias. The
//! aliases are how ONE place is known to the other registers — a plant
//! location (`plnt:PH1`), a data-centre room (`asim:HAL/R1`), the address
//! aspm carries — so asim's sites and rooms and plnt's locations stay where
//! they are kept and are no second place here.
//!
//! A place lies in a place of a wider kind (a room in a floor, a building or
//! a site), so no circle can be made. Codes and aliases compare without case.

use chrono::{DateTime, Utc};
use ifas_entity::{Asset, AssetResult};
use serde::{Deserialize, Serialize};

use crate::{AsumError, AsumResult, AsumStore};

const PLACES: &str = "place";

/// The kinds, the widest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaceKind {
    Site,
    Building,
    Floor,
    Room,
    /// A part of a room or a hall: a bay, a row, a cage.
    Zone,
}

impl PlaceKind {
    pub fn parse(s: &str) -> Option<PlaceKind> {
        Some(match s.trim() {
            "site" => PlaceKind::Site,
            "building" => PlaceKind::Building,
            "floor" => PlaceKind::Floor,
            "room" => PlaceKind::Room,
            "zone" => PlaceKind::Zone,
            _ => return None,
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceKind::Site => "site",
            PlaceKind::Building => "building",
            PlaceKind::Floor => "floor",
            PlaceKind::Room => "room",
            PlaceKind::Zone => "zone",
        }
    }
}

/// Where a place is on the earth, in degrees (WGS 84).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Coordinates {
    pub latitude: f64,
    pub longitude: f64,
}

impl Coordinates {
    /// `51.4778,-0.0015`
    pub fn parse(s: &str) -> Result<Coordinates, String> {
        let no = || format!("{s}: coordinates are LATITUDE,LONGITUDE in degrees — 48.1374,11.5755");
        let (a, b) = s.split_once(',').ok_or_else(no)?;
        let (latitude, longitude) = (a.trim().parse::<f64>().map_err(|_| no())?, b.trim().parse::<f64>().map_err(|_| no())?);
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            return Err(no());
        }
        Ok(Coordinates { latitude, longitude })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub place: String,
    pub name: String,
    pub kind: PlaceKind,
    /// The code of the place it lies in; empty = none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<Coordinates>,
    /// What the place is called in the other registers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub defined_at: DateTime<Utc>,
}

/// A code or an alias as they compare.
fn fold(s: &str) -> String {
    s.trim().to_lowercase()
}

impl Place {
    /// Does `value` (an asset's `physical.place`) name this place?
    pub fn is_called(&self, value: &str) -> bool {
        let v = fold(value);
        !v.is_empty() && (fold(&self.place) == v || self.aliases.iter().any(|a| fold(a) == v))
    }
}

/// THE HIERARCHY, read once.
#[derive(Debug, Clone, Default)]
pub struct Places(pub Vec<Place>);

/// A place with where it stands in the hierarchy and what is in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlaceRow {
    #[serde(flatten)]
    pub place: Place,
    /// 0 = lies in no place
    pub depth: usize,
    /// the assets whose place is this one
    pub assets: usize,
    /// those, and the assets of every place in it
    pub assets_below: usize,
}

impl Places {
    /// The place a value names.
    pub fn find(&self, value: &str) -> Option<&Place> {
        self.0.iter().find(|p| p.is_called(value))
    }

    fn children<'a>(&'a self, code: &'a str) -> impl Iterator<Item = &'a Place> {
        self.0.iter().filter(move |p| p.parent == code)
    }

    /// From the widest place down to `p` itself.
    pub fn path<'a>(&'a self, p: &'a Place) -> Vec<&'a Place> {
        let mut out = vec![p];
        // a kind is wider with every step, so there are at most five
        while let Some(up) = out.last().filter(|x| !x.parent.is_empty() && out.len() < 6).and_then(|x| self.0.iter().find(|q| q.place == x.parent)) {
            out.push(up);
        }
        out.reverse();
        out
    }

    /// Is `p` the place `code`, or does it lie in it?
    pub fn within(&self, p: &Place, code: &str) -> bool {
        self.path(p).iter().any(|x| x.place == code)
    }

    /// The coordinates of a place: its own, else those of the nearest place
    /// it lies in that has some.
    pub fn coordinates(&self, p: &Place) -> Option<Coordinates> {
        self.path(p).iter().rev().find_map(|x| x.coordinates)
    }

    /// Every place under the one it lies in, with the assets counted.
    pub fn tree(&self, assets: &[Asset]) -> Vec<PlaceRow> {
        let mut own: std::collections::BTreeMap<&str, usize> = Default::default();
        for a in assets {
            if let Some(p) = a.facets.physical.as_ref().and_then(|f| self.find(&f.place)) {
                *own.entry(&p.place).or_default() += 1;
            }
        }
        let mut out = Vec::new();
        for p in self.0.iter().filter(|p| p.parent.is_empty()) {
            self.branch(p, 0, &own, &mut out);
        }
        out
    }

    fn branch(&self, p: &Place, depth: usize, own: &std::collections::BTreeMap<&str, usize>, out: &mut Vec<PlaceRow>) -> usize {
        let i = out.len();
        let assets = own.get(p.place.as_str()).copied().unwrap_or(0);
        out.push(PlaceRow { place: p.clone(), depth, assets, assets_below: assets });
        let mut below = assets;
        for c in self.children(&p.place) {
            below += self.branch(c, depth + 1, own, out);
        }
        out[i].assets_below = below;
        below
    }
}

impl AsumStore {
    pub fn places(&self) -> AssetResult<Places> {
        Ok(Places(self.documents_of(PLACES)?))
    }

    /// Define (or redefine) a place; returns it and whether it was there. A
    /// code or an alias another place goes by, a parent that is not there or
    /// not of a wider kind, and a kind that no longer holds the places in it
    /// are refused.
    pub fn define_place(&self, code: &str, name: &str, kind: PlaceKind, parent: &str, coordinates: Option<Coordinates>, aliases: Vec<String>) -> AsumResult<(Place, bool)> {
        let refused = |why: String| Err(AsumError::Refused(why));
        let all = self.places()?;
        let given = code.trim();
        if given.is_empty() {
            return refused("a place has a code".into());
        }
        // a redefinition keeps the code as it was written first
        let was = all.0.iter().find(|p| fold(&p.place) == fold(given)).cloned();
        let code = was.as_ref().map_or(given.to_string(), |p| p.place.clone());
        let mut names: Vec<String> = Vec::new();
        for a in aliases.iter().map(|a| a.trim()).filter(|a| !a.is_empty() && fold(a) != fold(&code)) {
            if !names.iter().any(|n| fold(n) == fold(a)) {
                names.push(a.to_string());
            }
        }
        for n in std::iter::once(&code).chain(names.iter()) {
            if let Some(p) = all.0.iter().find(|p| p.place != code && p.is_called(n)) {
                return refused(format!("{n} is a name of the place {}", p.place));
            }
        }
        let parent = match parent.trim() {
            "" => String::new(),
            p => match all.find(p) {
                None => return refused(format!("the place {p} is not defined")),
                Some(up) if up.place == code => return refused(format!("{code} cannot lie in itself")),
                Some(up) if up.kind >= kind => return refused(format!("a {} does not lie in a {} ({})", kind.as_str(), up.kind.as_str(), up.place)),
                Some(up) => up.place.clone(),
            },
        };
        if let Some(c) = all.children(&code).find(|c| c.kind <= kind) {
            return refused(format!("the {} {} lies in it and does not lie in a {}", c.kind.as_str(), c.place, kind.as_str()));
        }
        let name = if name.trim().is_empty() { code.clone() } else { name.trim().to_string() };
        let p = Place { place: code.clone(), name, kind, parent, coordinates, aliases: names, defined_at: Utc::now() };
        self.put_document(PLACES, &fold(&code), &p)?;
        Ok((p, was.is_some()))
    }

    /// Delete a place; refused while another lies in it or an asset is
    /// there. `None` = there is none.
    pub fn delete_place(&self, code: &str) -> AsumResult<Option<Place>> {
        use ifas_entity::store::AssetStore;
        let all = self.places()?;
        let Some(p) = all.0.iter().find(|p| fold(&p.place) == fold(code)) else { return Ok(None) };
        let inside: Vec<&str> = all.children(&p.place).map(|c| c.place.as_str()).collect();
        if !inside.is_empty() {
            return Err(AsumError::Refused(format!("{} lie(s) in {}", inside.join(", "), p.place)));
        }
        let n = self.all_assets()?.iter().filter(|a| a.facets.physical.as_ref().is_some_and(|f| p.is_called(&f.place))).count();
        if n > 0 {
            return Err(AsumError::Refused(format!("{n} asset(s) are at {}", p.place)));
        }
        self.delete_document(PLACES, &fold(&p.place))?;
        Ok(Some(p.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::store::AssetStore;
    use ifas_entity::{FacetEvidence, FacetKind};

    fn at(s: &AsumStore, fqdn: &str, place: &str) {
        let a = host(fqdn, fqdn);
        let id = a.id;
        s.put_asset(a).unwrap();
        s.set_facet(&id, FacetKind::Physical, serde_json::json!({ "place": place }), FacetEvidence::new("asum", 1.0)).unwrap();
    }

    fn estate() -> AsumStore {
        let s = store();
        s.define_place("HAL", "Hall site", PlaceKind::Site, "", Some(Coordinates::parse("51.48, 11.97").unwrap()), vec![]).unwrap();
        s.define_place("HAL-B1", "", PlaceKind::Building, "hal", None, vec!["plnt:PH1".into(), " ".into()]).unwrap();
        s.define_place("HAL-B1-R2", "pump room", PlaceKind::Room, "HAL-B1", None, vec!["asim:HAL/R2".into()]).unwrap();
        s
    }

    // tests: define place
    #[test]
    fn a_place_lies_in_a_wider_one_and_goes_by_its_code_and_aliases() {
        let s = estate();
        let all = s.places().unwrap();
        let room = all.find("ASIM:hal/r2").unwrap();
        assert_eq!(all.path(room).iter().map(|p| p.place.as_str()).collect::<Vec<_>>(), ["HAL", "HAL-B1", "HAL-B1-R2"]);
        assert_eq!(all.coordinates(room).unwrap().latitude, 51.48, "the site's");
        assert_eq!(all.find("HAL-B1").unwrap().name, "HAL-B1", "no name = the code");
        assert!(all.find("").is_none() && all.find("HAL-B2").is_none());
        let no = |r: AsumResult<(Place, bool)>, why: &str| {
            let e = r.unwrap_err().to_string();
            assert!(e.contains(why), "{e}");
        };
        no(s.define_place("B9", "", PlaceKind::Building, "HAL-B1", None, vec![]), "does not lie in a building");
        no(s.define_place("B9", "", PlaceKind::Building, "NONE", None, vec![]), "not defined");
        no(s.define_place("B9", "", PlaceKind::Building, "HAL", None, vec!["PLNT:ph1".into()]), "a name of the place HAL-B1");
        no(s.define_place("plnt:ph1", "", PlaceKind::Site, "", None, vec![]), "a name of the place HAL-B1");
        no(s.define_place("HAL-B1", "", PlaceKind::Room, "HAL", None, vec![]), "lies in it");
        no(s.define_place("HAL", "", PlaceKind::Zone, "HAL", None, vec![]), "itself");
        no(s.define_place(" ", "", PlaceKind::Site, "", None, vec![]), "a code");
        // redefined: the same place, the code as it was
        let (p, existed) = s.define_place("hal-b1", "pump house", PlaceKind::Building, "HAL", None, vec![]).unwrap();
        assert!(existed && p.place == "HAL-B1" && p.aliases.is_empty());
        assert_eq!(s.places().unwrap().0.len(), 3);
        for bad in ["91,0", "0,181", "48.1", "a,b", ""] {
            assert!(Coordinates::parse(bad).is_err(), "{bad}");
        }
    }

    // tests: list places
    #[test]
    fn the_tree_counts_the_assets_of_a_place_and_of_every_place_in_it() {
        let s = estate();
        at(&s, "a.example.com", "plnt:PH1");
        at(&s, "b.example.com", "hal-b1-r2");
        at(&s, "c.example.com", "somewhere else");
        let all = s.places().unwrap();
        let t = all.tree(&s.all_assets().unwrap());
        assert_eq!(t.iter().map(|r| (r.place.place.as_str(), r.depth, r.assets, r.assets_below)).collect::<Vec<_>>(), [("HAL", 0, 0, 2), ("HAL-B1", 1, 1, 2), ("HAL-B1-R2", 2, 1, 1)]);
        assert!(all.within(all.find("HAL-B1-R2").unwrap(), "HAL") && !all.within(all.find("HAL").unwrap(), "HAL-B1"));
    }

    // tests: delete place
    #[test]
    fn a_place_with_a_place_or_an_asset_in_it_stays() {
        let s = estate();
        assert!(s.delete_place("HAL-B1").unwrap_err().to_string().contains("HAL-B1-R2"));
        at(&s, "b.example.com", "asim:HAL/R2");
        assert!(s.delete_place("HAL-B1-R2").unwrap_err().to_string().contains("1 asset(s)"));
        assert!(s.delete_place("NONE").unwrap().is_none());
        s.define_place("HAL-B2", "", PlaceKind::Building, "HAL", None, vec![]).unwrap();
        assert_eq!(s.delete_place("hal-b2").unwrap().unwrap().place, "HAL-B2");
        assert_eq!(s.places().unwrap().0.len(), 3);
    }
}
