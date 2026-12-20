---
kind: overview
---

# ao-uasm — the universal asset register

## The product reference of the one asset register — facets, classes, identity, the event log, merge and migration

*Consumers: product management, sales engineering, operators, the family's engineers*

**aomation GmbH**

*Overview document*

*The product reference of the **uasm** family (repo `ao-uasm`). Companion documents:*

- *[architecture](./architecture.md) — the technical specification;*
- *[commands](./commands.md) — the command reference;*
- *[assets](./assets.md) — what the family reads and writes.*

| | |
|---|---|
| classification | **product · asset management** |
| standard | ISO 55000 — an asset is an "item, thing or entity that has potential or actual value to an organization" |
| feeders | `ao-pasm` (the property activities), `ao-icam` (the ICT activities), `ao-disc` (discovery) |
| crates | `uasm-lib-stor` (the store) · `aoex-uasm` (the family CLI) |
| surfaces | CLI `aoex uasm <verb>` (8 verbs, one card each) · GUI: the Assets window · REST: `aoex uasm serve` (`/api/v1/uasm`) |
| state | one redb file, `$AO_UASM_STORAGE_REGISTER`, else `$AO_DATA/uasm/uasm.redb` |
| messages | `UASM<nnnn><severity>`, catalogue `specs/msgs/messages.yaml` |

## What it is for

- One register for every asset of the estate: a feed pump, a service van, a CT scanner, a rack server, a VM, a SaaS subscription.
- The standard knows no physical/ICT split, so the register has none.
- In AO's own text the word is **asset**; "universal asset" is used only where the text sets it against the old split.

## The facet model

- A **facet** says what an asset is made of; it is a fact about the thing.
- A **view** says how the asset is managed (stewardship, offering, consumption, condition); every view can look at every facet.

| facet | answers | holds |
|---|---|---|
| physical | does it have a body? | manufacturer, model, serial, place, mass, power, meters |
| compute | does it process? | processors and controllers (CPU, GPU, ECU, PLC), memory, storage |
| software | does it run code? | firmware, operating system, software, licences, update channel |
| connectivity | does it talk? | interfaces, addresses, protocols, exposure |
| data | does it produce or hold data? | kinds, classification, retention |
| autonomy | does it act by itself? | level (none · assisted · supervised · autonomous), safety functions, oversight, controller |

- An asset carries only the facets there is evidence for.
- Every facet carries its evidence: the family that wrote it, when, and the confidence.
- A **class** names what an asset is and the facets it is expected to have.
- A facet the class expects and the asset lacks is a **gap** — the completeness of the register.
- An asset of a class outside the catalogue has no expectations and no gaps.
- A record written before facets existed reads its old exclusive kind as a class and the facets that kind implies.

## Identity

- `AssetId` is content-addressed from the primary identity key the asset was created under.
- A sighting that names the stored primary key as an alias and brings another primary key moves the asset to that key; the id, the events and the records stay.
- `Code{namespace, code}` is a register's code (`pasm:PMP-01`); the case of the code is kept.
- `Serial{manufacturer, serial}` is a manufacturer's serial; it compares without case, blanks or dashes.
- An asset may hold any number of further keys as aliases (FQDN, MAC, serial, code …).
- Assets that share a serial are one asset: `merge` unites them.
- In a merge, the asset the register has known longest keeps its id.

## The event log

- Every change of an asset is an event: `{seq, at, family, what, data}`.
- The log is append-only: nothing in it is edited or deleted.
- A changing verb names the account that ran it (`by` in the event data).
- A merged or deleted asset keeps its events; `show` reads the events of the assets merged into an asset as part of its history.
- A later sighting by discovery is provenance on the asset; where it changes the asset's name, class, tags or meta, one `refreshed` event names the changes.
- A sighting refreshes the tag keys it names (`key=value` replaces, `key=` removes, a plain tag is added) and the meta fields it says; every other tag and field stays.

## Records

- Beside each asset the store keeps two per-discipline records.
- The **CI record** (icsf CMDB): impact analysis runs on the stored relationships.
- The **register record** (icaf): the lifecycle; it is adopted once and never reset by re-discovery.
- A feeding family keeps its own **records** beside the asset: pasm's property record (owner, criticality, state, attributes) under `pasm`/code.
- A merge moves the absorbed asset's records to the asset that stays.

## The feeders

- pasm writes its assets, events and records into this register; it keeps no store of its own.
- icam ingests discovery output into this register; its SAM and DCIM data stay in icam's store.
- disc streams into this register through `StreamingSink<UasmStore>`.
- A feeder writes a whole change as one transaction (`UasmStore::atomically`).

## Migration

- `migrate --from pasm` takes in pasm's register file.
- `migrate --from icam` takes in icam's store.
- A migration is a dry run unless `--real true`.
- A migration is repeatable: a real run over an unchanged source writes nothing.
- A further `migrate --from pasm` brings the assets taken in before up to date with what pasm says now.
- A migration never changes its source.
- An asset arriving with an identity the store already holds is merged with the stored asset; the one known longest keeps its id.

## Limits

- The class catalogue is the built-in one; an estate's own classes are not stored yet.
- `merge` joins by serial only; a join by register code across two registers is not offered.
- The identity index holds one asset per key: before a merge, a serial two assets carry answers with the one written last.
- The SAM and DCIM data of an icam store stay with icam; `migrate --from icam` takes the assets, relationships and their records.
