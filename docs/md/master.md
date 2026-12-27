---
kind: overview
---

# asum — the universal asset register

## The product reference of the one asset register — facets, classes, identity, the event log, merge and migration

*Consumers: product management, sales engineering, operators, the family's engineers*

**aomation GmbH**

*Overview document*

*The product reference of the **asum** family (repo `ao-asum`). Companion documents:*

- *[architecture](./architecture.md) — the technical specification;*
- *[commands](./commands.md) — the command reference;*
- *[assets](./assets.md) — what the family reads and writes.*

| | |
|---|---|
| classification | **product · asset management** |
| standard | ISO 55000 — an asset is an "item, thing or entity that has potential or actual value to an organization" |
| feeders | `ao-aspm` (the property activities), `ao-asim` (the ICT activities), `ao-disc` (discovery) |
| crates | `asum-lib-stor` (the store) · `aoex-asum` (the family CLI) |
| surfaces | CLI `aoex asum <command>` (one card per command) · GUI: the Assets window · REST: `aoex asum serve` (`/api/v1/asum`) |
| state | one redb file, `$AO_ASUM_STORAGE_REGISTER`, else `$AO_DATA/asum/asum.redb` |
| messages | `ASUM<nnnn><severity>`, catalogue `specs/msgs/messages.yaml` |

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
- The estate defines classes of its own beside the built-in catalogue (`aoex asum define class`): the facets an asset of the class is expected to have, and the class's own **attributes** — a medical device's UDI, a controller's safety level, a device's network zone — each typed (`text`, `number`, `bool`, `date`), required or not.
- An asset's attribute values are written by `aoex asum set attributes`, each checked against its class; a required attribute the asset lacks is a gap as well.
- An asset of a class nobody defined has no expectations and no gaps.
- The place of an asset is one value of its physical facet; the **places** (`aoex asum define place`) give it a hierarchy — site, building, floor, room, zone, with coordinates — and the names plnt, asim and aspm have for the same place.
- A record written before facets existed reads its old exclusive kind as a class and the facets that kind implies.

## Identity

- `AssetId` is content-addressed from the primary identity key the asset was created under.
- A sighting that names the stored primary key as an alias and brings another primary key moves the asset to that key; the id, the events and the records stay.
- `Code{namespace, code}` is a register's code (`aspm:PMP-01`); the case of the code is kept.
- `Serial{manufacturer, serial}` is a manufacturer's serial; it compares without case, blanks or dashes.
- An asset may hold any number of further keys as aliases (FQDN, MAC, serial, code …).
- Assets the identification rules make one are one asset: `merge` unites them; the built-in rule is the same serial.
- The estate names its own identification rules (`define identification-rule --keys --class --priority`); the first rule by priority that finds values on both sides decides whether two assets are one.
- A source may be the authority for a field (`set authority --facet --source`): its value is kept over every other source's, in a feed and in `reconcile`, which unites the assets the rules make one and decides the reviews the authority decides.
- In a merge, the asset the register has known longest keeps its id.

## The event log

- Every change of an asset is an event: `{seq, at, family, what, data}`.
- The log is append-only: nothing in it is edited or deleted.
- A changing command names the account that ran it (`by` in the event data).
- A merged or deleted asset keeps its events; `show` reads the events of the assets merged into an asset as part of its history.
- A later sighting by discovery is provenance on the asset; where it changes the asset's name, class, tags or meta, one `refreshed` event names the changes.
- A sighting refreshes the tag keys it names (`key=value` replaces, `key=` removes, a plain tag is added) and the meta fields it says; every other tag and field stays.

## Records

- Beside each asset the store keeps two per-discipline records.
- The **CI record** (icsf CMDB): impact analysis runs on the stored relationships.
- The **register record** (asfm): the lifecycle; it is adopted once and never reset by re-discovery.
- A feeding family keeps its own **records** beside the asset: aspm's property record (owner, criticality, state, attributes) under `aspm`/code.
- A merge moves the absorbed asset's records to the asset that stays.

## The feeders

- aspm keeps its property register in a file of its own; `migrate --from aspm` takes its assets, events and records in and, run again, brings them up to date.
- asim ingests discovery output into this register; its SAM and DCIM data stay in asim's store.
- disc streams into this register through `StreamingSink<AsumStore>`.
- A feeder writes a whole change as one transaction (`AsumStore::atomically`).

## Migration

- `migrate --from aspm` takes in aspm's register file.
- `migrate --from asim` takes in asim's store.
- A migration is a dry run unless `--real true`.
- A migration is repeatable: a real run over an unchanged source writes nothing.
- A further `migrate --from aspm` brings the assets taken in before up to date with what aspm says now.
- A migration never changes its source.
- An asset arriving with an identity the store already holds is merged with the stored asset; the one known longest keeps its id.

## Limits

- An estate class has a code of its own: a built-in class is not redefined, nor does an estate class take a facet away from one.
- `merge` joins by the estate's identification rules; an estate without rules joins by serial alone.
- The identity index holds one asset per key: before a merge, a serial two assets carry answers with the one written last.
- The SAM and DCIM data of an asim store stay with asim; `migrate --from asim` takes the assets, relationships and their records.
