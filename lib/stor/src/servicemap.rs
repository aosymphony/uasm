//! SERVICE MAPS: what a service needs, read from the connections discovery
//! recorded. A map names the service, its ENTRY (the listener its users
//! reach) and who answers for it; its members are found by following
//! `DependsOn` from a listener and `HostedOn` to its host. A connection
//! discovery could give to no process is the host's: it may be any
//! service's there, so a map counts these and follows them only when asked.
//! A map keeps what it saw, so a refresh says what joined and what left.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use chrono::{DateTime, Duration, Utc};
use ifas_entity::store::AssetStore;
use ifas_entity::{Asset, AssetId, AssetMeta, Relationship, RelationshipKind};
use serde::{Deserialize, Serialize};

use crate::{UasmError, UasmResult, UasmStore};

const KIND: &str = "service-map";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub asset: String,
    pub name: String,
    /// `entry` | `service` | `host`.
    pub role: String,
    /// Dependency levels from the entry.
    pub level: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Link {
    pub from: String,
    pub to: String,
    /// `depends-on` | `host-depends-on` (the host's, no process told) |
    /// `hosted-on`.
    pub kind: String,
}

/// What a refresh found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapChange {
    pub at: DateTime<Utc>,
    pub by: String,
    pub joined: Vec<String>,
    pub left: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServiceMap {
    pub service: String,
    /// The asset id of the entry.
    pub entry: String,
    pub entry_name: String,
    pub owner: String,
    /// How many dependency levels are followed.
    pub hops: u32,
    /// A connection not seen for this many days is no dependency any more.
    pub days: u32,
    /// Follow the connections of a host that no process could be told for.
    #[serde(default)]
    pub host_connections: bool,
    /// Such connections of its hosts that were not followed.
    #[serde(default)]
    pub unattributed: usize,
    pub at: DateTime<Utc>,
    pub members: Vec<Member>,
    pub links: Vec<Link>,
    #[serde(default)]
    pub changes: Vec<MapChange>,
}

/// A listener no map covers yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub asset: String,
    pub name: String,
    /// What it depends on directly.
    pub depends_on: usize,
}

fn is_service(a: &Asset) -> bool {
    matches!(&a.kind, ifas_entity::AssetKind::Other { category, kind } if category == "application" && kind == "service")
}

fn walk(entry: &Asset, assets: &BTreeMap<AssetId, Asset>, rels: &[Relationship], hops: u32, by_host: bool) -> (Vec<Member>, Vec<Link>, usize) {
    let mut out: BTreeMap<AssetId, Vec<&Relationship>> = BTreeMap::new();
    for r in rels {
        out.entry(r.from).or_default().push(r);
    }
    let of = |id: &AssetId, k: RelationshipKind| out.get(id).into_iter().flatten().filter(move |r| r.kind == k).map(|r| r.to).collect::<Vec<_>>();
    let name = |id: &AssetId| assets.get(id).map_or_else(|| id.to_hex()[..12].to_string(), |a| a.name.clone());
    let mut members = vec![Member { asset: entry.id.to_hex(), name: entry.name.clone(), role: "entry".into(), level: 0 }];
    let mut links = BTreeSet::new();
    let mut unattributed = 0;
    let mut seen = BTreeSet::from([entry.id]);
    let mut queue = VecDeque::from([(entry.id, 0u32)]);
    while let Some((id, level)) = queue.pop_front() {
        let mut next: Vec<(AssetId, AssetId, &str)> = of(&id, RelationshipKind::DependsOn).into_iter().map(|t| (id, t, "depends-on")).collect();
        for host in of(&id, RelationshipKind::HostedOn) {
            links.insert(Link { from: id.to_hex(), to: host.to_hex(), kind: "hosted-on".into() });
            let new = seen.insert(host);
            if new {
                members.push(Member { asset: host.to_hex(), name: name(&host), role: "host".into(), level });
            }
            let loose = of(&host, RelationshipKind::DependsOn);
            if by_host {
                next.extend(loose.into_iter().map(|t| (host, t, "host-depends-on")));
            } else if new {
                unattributed += loose.len();
            }
        }
        if level >= hops {
            continue;
        }
        for (from, to, kind) in next {
            links.insert(Link { from: from.to_hex(), to: to.to_hex(), kind: kind.into() });
            if seen.insert(to) {
                members.push(Member { asset: to.to_hex(), name: name(&to), role: "service".into(), level: level + 1 });
                queue.push_back((to, level + 1));
            }
        }
    }
    (members, links.into_iter().collect(), unattributed)
}

impl UasmStore {
    /// The entry of a service: an asset as [`UasmStore::find`] names it, or
    /// the listener `host:port`.
    pub fn service_entry(&self, key: &str) -> UasmResult<Asset> {
        match self.find(key) {
            Err(UasmError::NotFound(_)) => {}
            r => return r,
        }
        let (host, port) = key.trim().rsplit_once(':').unwrap_or((key.trim(), ""));
        let mut hits: Vec<Asset> = self
            .all_assets()?
            .into_iter()
            .filter(|a| is_service(a))
            .filter(|a| match &a.meta {
                AssetMeta::Other(bag) => {
                    let is = |k: &str, v: &str| bag.get(k).is_some_and(|x| x.eq_ignore_ascii_case(v));
                    is("port", port) && (is("host", host) || is("address", host))
                }
                _ => false,
            })
            .collect();
        match hits.len() {
            1 => Ok(hits.remove(0)),
            0 => Err(UasmError::Refused(format!("no listener {key} in the register — aoex disc discover --kind connections records them"))),
            n => Err(UasmError::Refused(format!("{key} names {n} listeners — give the id"))),
        }
    }

    /// Read what `m` consists of now into it.
    fn look(&self, m: &mut ServiceMap, entry: &Asset, now: DateTime<Utc>) -> UasmResult<()> {
        let since = now - Duration::days(i64::from(m.days));
        let assets = self.all_assets()?.into_iter().map(|a| (a.id, a)).collect();
        // where a listener runs does not age: only a connection may end
        let rels: Vec<Relationship> = self.all_rels()?.into_iter().filter(|r| r.kind != RelationshipKind::DependsOn || r.last_seen >= since).collect();
        (m.members, m.links, m.unattributed) = walk(entry, &assets, &rels, m.hops, m.host_connections);
        (m.at, m.entry, m.entry_name) = (now, entry.id.to_hex(), entry.name.clone());
        Ok(())
    }

    /// Map a service from its entry and keep the map.
    #[allow(clippy::too_many_arguments)]
    pub fn create_service_map(&self, service: &str, entry: &Asset, owner: &str, hops: u32, days: u32, host_connections: bool, by: &str, now: DateTime<Utc>) -> UasmResult<ServiceMap> {
        let service = service.trim();
        if service.is_empty() || owner.trim().is_empty() {
            return Err(UasmError::Refused("a service map needs the service's name and who answers for it".into()));
        }
        if self.document::<ServiceMap>(KIND, service)?.is_some() {
            return Err(UasmError::Refused(format!("there is a service map {service} — refresh it, or delete it first")));
        }
        let mut m = ServiceMap {
            service: service.into(),
            entry: String::new(),
            entry_name: String::new(),
            owner: owner.trim().into(),
            hops,
            days,
            host_connections,
            unattributed: 0,
            at: now,
            members: vec![],
            links: vec![],
            changes: vec![],
        };
        self.look(&mut m, entry, now)?;
        m.changes.push(MapChange { at: now, by: by.into(), joined: m.members.iter().map(|x| x.name.clone()).collect(), left: vec![] });
        self.put_document(KIND, service, &m)?;
        Ok(m)
    }

    pub fn service_map(&self, service: &str) -> UasmResult<ServiceMap> {
        self.document(KIND, service.trim())?.ok_or_else(|| UasmError::Refused(format!("no service map {service}")))
    }

    pub fn service_maps(&self) -> UasmResult<Vec<ServiceMap>> {
        Ok(self.documents_of(KIND)?)
    }

    /// Read the connections again. The change says what joined and what
    /// left; without one nothing but the time is written.
    pub fn refresh_service_map(&self, service: &str, by: &str, now: DateTime<Utc>) -> UasmResult<(ServiceMap, MapChange)> {
        let mut m = self.service_map(service)?;
        let id = crate::events::parse_hex_id(&m.entry).ok_or_else(|| UasmError::NotFound(m.entry.clone()))?;
        let entry = self.get_asset(&id)?.ok_or_else(|| UasmError::Refused(format!("service map {service}: its entry {} is no longer in the register", m.entry_name)))?;
        let before = m.members.clone();
        self.look(&mut m, &entry, now)?;
        let ids = |v: &[Member]| v.iter().map(|x| x.asset.clone()).collect::<BTreeSet<_>>();
        let (old, new) = (ids(&before), ids(&m.members));
        let names = |v: &[Member], not: &BTreeSet<String>| v.iter().filter(|x| !not.contains(&x.asset)).map(|x| x.name.clone()).collect::<Vec<_>>();
        let c = MapChange { at: now, by: by.into(), joined: names(&m.members, &old), left: names(&before, &new) };
        if !c.joined.is_empty() || !c.left.is_empty() {
            m.changes.push(c.clone());
        }
        self.put_document(KIND, &m.service, &m)?;
        Ok((m, c))
    }

    pub fn delete_service_map(&self, service: &str) -> UasmResult<()> {
        self.service_map(service)?;
        Ok(self.delete_document(KIND, service.trim())?)
    }

    /// The listeners that depend on something, that nothing in the register
    /// depends on, and that no map has: where a service may begin.
    pub fn service_candidates(&self) -> UasmResult<Vec<Candidate>> {
        let mapped: BTreeSet<String> = self.service_maps()?.iter().flat_map(|m| m.members.iter().map(|x| x.asset.clone())).collect();
        let rels = self.all_rels()?;
        let services: BTreeSet<AssetId> = self.all_assets()?.iter().filter(|a| is_service(a)).map(|a| a.id).collect();
        let needed: BTreeSet<AssetId> = rels.iter().filter(|r| r.kind == RelationshipKind::DependsOn && services.contains(&r.from)).map(|r| r.to).collect();
        let mut out: Vec<Candidate> = self
            .all_assets()?
            .iter()
            .filter(|a| services.contains(&a.id) && !needed.contains(&a.id) && !mapped.contains(&a.id.to_hex()))
            .map(|a| Candidate {
                asset: a.id.to_hex(),
                name: a.name.clone(),
                depends_on: rels.iter().filter(|r| r.kind == RelationshipKind::DependsOn && r.from == a.id).count(),
            })
            .filter(|c| c.depends_on > 0)
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use ifas_entity::{AssetKind, IdentityKey};

    fn svc(host: &str, port: u16) -> Asset {
        let bag = [("host", host.to_string()), ("port", port.to_string())].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        Asset::new(
            IdentityKey::Opaque { namespace: "service".into(), value: format!("tcp/{host}:{port}") },
            AssetKind::Other { category: "application".into(), kind: "service".into() },
            format!("p:{port} on {host}"),
            AssetMeta::Other(bag),
            sighting(),
        )
    }

    fn rel(a: &Asset, b: &Asset, k: RelationshipKind) -> Relationship {
        Relationship::new(a.id, b.id, k, sighting())
    }

    /// web:443 → app:8080 (by process), app's host → db:5432 (no process);
    /// other:99 runs on the web host and belongs to nobody's service.
    fn estate() -> (UasmStore, Vec<Asset>) {
        use RelationshipKind::{DependsOn, HostedOn};
        let s = store();
        let h = [host("h1.example.org", "h1"), host("h2.example.org", "h2"), host("h3.example.org", "h3")];
        let v = [svc("h1", 443), svc("h2", 8080), svc("h3", 5432), svc("h1", 99)];
        let rels = vec![
            rel(&v[0], &h[0], HostedOn),
            rel(&v[1], &h[1], HostedOn),
            rel(&v[2], &h[2], HostedOn),
            rel(&v[3], &h[0], HostedOn),
            rel(&v[0], &v[1], DependsOn),
            rel(&h[1], &v[2], DependsOn),
        ];
        let all: Vec<Asset> = h.iter().chain(v.iter()).cloned().collect();
        s.ingest(all.clone(), rels).unwrap();
        (s, all)
    }

    fn names(m: &ServiceMap) -> Vec<(&str, &str, u32)> {
        m.members.iter().map(|x| (x.name.as_str(), x.role.as_str(), x.level)).collect()
    }

    #[test]
    fn a_map_follows_the_connections_and_names_nothing_it_did_not_see() {
        let (s, _) = estate();
        assert_eq!(s.service_candidates().unwrap().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["p:443 on h1"]);
        let e = s.service_entry("h1:443").unwrap();
        assert!(s.service_entry("h1:444").is_err());
        let m = s.create_service_map("shop", &e, "web team", 5, 30, true, "ann", Utc::now()).unwrap();
        assert_eq!(
            names(&m),
            [("p:443 on h1", "entry", 0), ("h1", "host", 0), ("p:8080 on h2", "service", 1), ("h2", "host", 1), ("p:5432 on h3", "service", 2), ("h3", "host", 2)]
        );
        assert!(m.links.iter().any(|l| l.kind == "host-depends-on"), "said where no process could be told");
        assert!(s.service_candidates().unwrap().is_empty());
        let p = s.create_service_map("told", &e, "x", 5, 30, false, "ann", Utc::now()).unwrap();
        assert_eq!((p.members.len(), p.unattributed), (4, 1), "a connection of the host is counted, not claimed");
        assert!(s.create_service_map("shop", &e, "x", 5, 30, true, "ann", Utc::now()).is_err());
        assert!(s.create_service_map("two", &e, "", 5, 30, true, "ann", Utc::now()).is_err());
        let one = s.create_service_map("near", &e, "x", 1, 30, true, "ann", Utc::now()).unwrap();
        assert_eq!(one.members.len(), 4, "one level");
        s.delete_service_map("near").unwrap();
        assert!(s.service_map("near").is_err());
    }

    #[test]
    fn a_refresh_says_what_joined_and_what_left() {
        let (s, v) = estate();
        let e = s.service_entry("h1:443").unwrap();
        s.create_service_map("shop", &e, "web team", 5, 30, true, "ann", Utc::now()).unwrap();
        let (_, c) = s.refresh_service_map("shop", "ann", Utc::now()).unwrap();
        assert_eq!((c.joined.len(), c.left.len()), (0, 0));
        s.ingest(vec![], vec![rel(&v[4], &v[6], RelationshipKind::DependsOn)]).unwrap();
        let (m, c) = s.refresh_service_map("shop", "ann", Utc::now()).unwrap();
        assert_eq!((c.joined.clone(), m.members.len()), (vec!["p:99 on h1".to_string()], 7));
        // forty days on no connection was seen again
        let (m, c) = s.refresh_service_map("shop", "bob", Utc::now() + Duration::days(40)).unwrap();
        assert_eq!((m.members.len(), c.left.len(), m.changes.len()), (2, 5, 3), "the entry and its host stay: {c:?}");
    }
}
