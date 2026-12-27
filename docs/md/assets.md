---
kind: reference
---

# asum assets — what the register holds

## What the register holds, and what each command reads and writes

*Consumers: operators, workflow authors, the family's engineers*

**aomation GmbH**

*Reference document*

## 1. Overview

| what | what it is | created by | changed by | removed by | read by |
|---|---|---|---|---|---|
| asset | anything of value: a pump, a vehicle, a scanner, a server, a VM, a subscription | `ingest`, `migrate` | `ingest`, `set facet`, `merge`, `reconcile`, `migrate` | `merge`, `reconcile` (the absorbed asset) | `show`, `list`, `stats` |
| identity | a key that names an asset: code, serial, FQDN, MAC … | with the asset | `set facet` (a serial), `merge` | never — a merged key resolves to the kept asset | `show --code`, `show --serial` |
| facet | what the asset is made of | `set facet`, `migrate`, `ingest` | `set facet`, `merge`, `ingest` | never | `show`, `list --facet` |
| class | what the asset is called | `ingest`, `migrate` | `merge` (when the kept asset has none) | never | `show`, `list --class`, `classes` |
| gap | a facet the class expects and the asset lacks | computed | — | — | `show`, `list --gaps`, `stats` |
| relationship | one asset to another (hosted on, depends on …) | `ingest`, `migrate` | `merge` (re-pointed) | `merge` (an edge onto itself) | — |
| identification rule | when two assets are one: keys, class, priority; a part of the estate's rule set | `define identification-rule`, `aoex asim import rules` | `define identification-rule` (same name) | `delete identification-rule` | `list identification-rule`, `merge`, `reconcile` |
| authority | whose word counts for a guarded field: one source over every other one; a part of the estate's rule set | `set authority`, `aoex asim import rules` | `set authority` | `set authority --source none` | `list identification-rule`, the guard, `reconcile` |
| event | one fact in an asset's life | every changing command | never | never | `show` |
| CI record | the CMDB's entry for the asset | every write of an asset | every write (the status is kept) | `merge` (the absorbed asset) | the CMDB (icsf) |
| contract | a warranty, lease, support, subscription or maintenance contract; a document of the register | `aoex asim create contract` | `renew`, `cancel contract`, `add`/`remove contract-asset` | `delete contract` (one that covers nothing) | `aoex asim list contracts`, `show contract` |
| cost, depreciation | records of the asset under the disciplines `cost` and `depreciation` | `aoex asim add cost`, `set depreciation` | `set depreciation` | never | `aoex asim list costs`, `report value` |
| disposal | how an asset leaves: the proof of the wipe, who asked, who approved | `aoex asim request disposal` | `approve disposal`, `reject disposal` | never | `aoex asim list disposals` |
| place | a site, a building, a floor, a room or a zone, and the place it lies in | `aoex asum define place`, `aoex asum import cobie` | the same | `aoex asum delete place` (none in it, no asset at it) | `aoex asum list places` |
| register record | the lifecycle of the asset | the first write of an asset | `aoex asim adopt asset`, `aoex asim transition asset`, the register (asfm) | `merge` (the absorbed asset; a managed record is kept over one discovery only found) | `aoex asim audit assets`, the register (asfm) |

## 2. The asset

| field | meaning |
|---|---|
| `id` | content-addressed from the primary identity key the asset was created under; it stays when the asset is moved to another key |
| `primary_identity` | the key the asset was built around |
| `aliases` | every other key known to name it |
| `name` | what it is, in plain words |
| `class` | what it is called; empty on an old record, which reads the class its kind stands for |
| `facets` | what it is made of — only the facets there is evidence for |
| `kind`, `meta` | the old exclusive kind and its metadata, kept readable; a later sighting of the same type overwrites the meta fields it says |
| `tags` | `key=value` and plain tags; a later sighting replaces the keys it names, removes a key it names without a value, adds its plain tags |
| `provenance` | every sighting, oldest first |

## 3. The event

| field | meaning |
|---|---|
| `seq` | 1, 2, 3 … per asset |
| `at` | when it happened |
| `family` | the family that wrote it |
| `what` | `created`, `rekeyed`, `refreshed`, `facet-set`, `class-set`, `attributes-set`, `related`, `unrelated`, `merged`, `merged-into`, `split`, `split-from`, `facet-conflict`, `authority-decided`, `facet-review-decided`, `retired`, `migrated`, `adopted`, `transitioned`, `contract-added`, `contract-removed`, `contract-renewed`, `contract-cancelled`, `cost-added`, `depreciation-set`, `disposal-requested`, `disposal-rejected`, `disposed`, or an aspm event (`acquired`, `moved`, `transferred`, `revalued`, `state-changed`, `retired`, `disposed`) |
| `data` | the event's own fields; `by` names the account |

## 4. Files

| file | written by | read by |
|---|---|---|
| `$AO_DATA/asum/asum.redb` (or `$AO_ASUM_STORAGE_REGISTER`, or `--store`) | the changing commands | every command |
| aspm's register file | aspm | `migrate --from aspm` (only read) |
| asim's `asim.redb` | asim | `migrate --from asim` (a copy is opened) |
| `$AO_DATA/asum/msgs/` | the message handler | the message views |
