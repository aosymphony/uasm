# ao-uasm — universal asset management

The one asset register of the estate.

> **product · asset management** · surfaces: **CLI** (`aoex uasm`) · **GUI** (the Assets window) · **REST** (`aoex uasm serve`, `/api/v1/uasm`)

```bash
aoex uasm migrate --from pasm --source "$AO_DATA/pasm/live/register.json"          # dry run
aoex uasm migrate --from pasm --source "$AO_DATA/pasm/live/register.json" --real true
aoex uasm ingest --files host-01.json rels.json                                    # discovery output
aoex uasm set facet --id 3fa2 --facet physical --set serial=CT-4711 --set place=radiology
aoex uasm merge                                                                   # dry run: who shares a serial
aoex uasm show --code pasm:PMP-01
aoex uasm list --gaps true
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
- A register code is a key: `Code{namespace, code}` (`pasm:PMP-01`).
- A manufacturer's serial is a key: `Serial{manufacturer, serial}`, compared without case, blanks or dashes.
- The serial is the natural join: the same scanner on a nameplate and in discovery.
- `merge` unites the assets that share a serial; every key stays as an alias.

## Who owns what

- uasm owns the register: assets, identities, facets, relationships and the event log.
- pasm keeps the property activities (acquire, move, transfer, value, book, dispose) in a register of its own, taken in with `migrate --from pasm`.
- icam keeps the ICT activities (discovery ingest, software asset management, licences, DCIM) on any asset that has the facets.
- disc streams discovery into the register.
- plnt names an asset by its uasm id or its code and keeps no copy.

## Nothing is edited or deleted

- Every change of an asset is an event: `created`, `facet-set`, `class-set`, `merged`, `migrated`, and the events taken in from pasm.
- The event log is append-only; the store has no call that changes or removes an event.
- An asset merged into another keeps its events; `show` reads them as part of the history.

## The crates

| crate | what it is |
|---|---|
| `uasm-lib-stor` | the store: the fndn AssetStore over redb kv and the graph store, the CI and register records, the event log, facets, gaps, merge by serial, migration |
| `aoex-uasm` | the family CLI — every verb with its card under `specs/run/wf/base/`, routed by the shared family router, its messages numbered `UASM…` from `specs/msgs/messages.yaml` |

| | |
|---|---|
| Classification | product · asset management |
| Family code | `uasm` |
| Store | `$AO_UASM_STORAGE_REGISTER`, else `$AO_DATA/uasm/uasm.redb` |
| Standard | ISO 55000 |

## Documents

- [master](docs/md/master.md) — the product reference.
- [architecture](docs/md/architecture.md) — the store, the records, the event log, the migration.
- [commands](docs/md/commands.md) — every verb and its flags.
- [assets](docs/md/assets.md) — what the register holds and what each command reads and writes.
