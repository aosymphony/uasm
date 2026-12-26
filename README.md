# asum — universal asset management

The one asset register of the estate: every asset — a pump, a vehicle, a CT scanner, a server, a VM, a SaaS subscription — once, with no physical/ICT split, for the operators who keep the register and the families that work on it (aspm, asim, disc, plnt).

> **product · asset management** · surfaces: **CLI** (`aoex asum`) · **GUI** (the Assets window) · **REST** (`aoex asum serve`, `/api/v1/asum`)

```bash
aoex asum migrate --from aspm --source "$AO_DATA/aspm/live/register.json"          # dry run
aoex asum migrate --from aspm --source "$AO_DATA/aspm/live/register.json" --real true
aoex asum ingest --files host-01.json rels.json                                    # discovery output
aoex asum set facet --id 3fa2 --facet physical --set serial=CT-4711 --set place=radiology
aoex asum merge                                                                   # dry run: which assets are one
aoex asum show --code aspm:PMP-01
aoex asum list --gaps true
```

## What an asset is

- An asset is anything of value to the organization (ISO 55000).
- The register knows no physical/ICT split: a pump, a car, a CT scanner, a server, a VM and a SaaS subscription are all assets.
- What an asset is made of is its **facets**: physical, compute, software, connectivity, data, autonomy.
- An asset carries only the facets there is evidence for; an absent facet means "not known to have it".
- Every facet records who wrote it, when, and how sure it was.
- What an asset is called is its **class** (`pump`, `vehicle`, `ct-scanner`, `server`, `vm` …).
- A class names the facets it expects; a facet the class expects and the asset lacks is a **gap**.
- The management views (stewardship, offering, consumption, condition) look at the facets; they are not facets.

## Identity

- One `AssetId` per asset, content-addressed from its primary identity key.
- A register code is a key: `Code{namespace, code}` (`aspm:PMP-01`).
- A manufacturer's serial is a key: `Serial{manufacturer, serial}`, compared without case, blanks or dashes.
- The serial is the natural join: the same scanner on a nameplate and in discovery.
- `merge` unites the assets the estate's identification rules make one; without rules of its own the estate has one rule: the same serial. Every key stays as an alias.

## Who owns what

- asum owns the register: assets, identities, facets, relationships and the event log.
- aspm keeps the property activities (acquire, move, transfer, value, book, dispose) in a register file of its own; `migrate --from aspm` takes its assets in, and the trigger `aspm-follow` can do it after every write.
- asim keeps the ICT activities (discovery ingest, software asset management, licences, DCIM) on any asset that has the facets.
- disc streams discovery into the register.
- plnt names an asset by its asum id or its code and keeps no copy.

## Nothing is edited or deleted

- Every change of an asset is an event — `created`, `refreshed`, `facet-set`, `class-set`, `related`, `merged`, `split`, `retired`, `migrated` and more ([assets](docs/md/assets.md) §3) — beside the events taken in from aspm.
- The event log is append-only; the store has no call that changes or removes an event.
- An asset merged into another keeps its events; `show` reads them as part of the history.

## The crates

| crate | what it is |
|---|---|
| `asum-lib-stor` | the store: the fndn AssetStore over redb kv and the graph store, the CI and register records, the event log, facets, gaps, merge by serial, migration |
| `aoex-asum` | the family CLI — every command with its card under `specs/run/wf/base/` or `specs/run/wf/atomic/`, routed by the shared family router, its messages numbered `ASUM…` from `specs/msgs/messages.yaml` |

| | |
|---|---|
| Classification | product · asset management |
| Family code | `asum` |
| Store | `$AO_ASUM_STORAGE_REGISTER`, else `$AO_DATA/asum/asum.redb` |
| Standard | ISO 55000 |

## Documents

- [master](docs/md/master.md) — the product reference.
- [architecture](docs/md/architecture.md) — the store, the records, the event log, the migration.
- [commands](docs/md/commands.md) — every command and its flags.
- [assets](docs/md/assets.md) — what the register holds and what each command reads and writes.
- [iso55001](docs/md/iso55001.md) — ISO 55001 clause by clause against the commands of the register.
