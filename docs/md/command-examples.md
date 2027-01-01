---
kind: reference
title: ASUM — examples of every command
---

# ASUM: examples of every command

35 commands, 76 examples. Find the task in the list, copy the call, change the names.

Names, paths and addresses are examples (`example.com`, `192.0.2.x`, `/srv/demo`). A secret is always a reference (`safe://…`, `file:…`, `env:…`), never a value.

What stands behind an example:

- **tested in** a scenario: the test suite runs a call with these parameters; names and paths are replaced here. *Needs the real system* means the scenario runs only where that system is present.
- **checked against the command's parameters**: every name and value is accepted, but nobody ran this call in a test.

Every parameter of a command: `aoex asum <command> --help`. The tests: [`tests.md`](tests.md).

## Find a task

**Look** (see, changing nothing)

| You want to | Command |
|---|---|
| The estate's identification rules in the order they are asked, the values that say nothing | [`list identification-rule`](#asum-list-identification-rule) |
| The hardware model catalogue | [`models`](#asum-models) |
| The places — sites, buildings, floors, rooms, zones — each under the one it lies | [`list places`](#asum-list-places) |
| The register, or the part of it with a facet, of a class, with gaps, or that filters over any field match | [`list`](#asum-list) |
| One asset, whole | [`show`](#asum-show) |
| What changed in the register between two days | [`diff`](#asum-diff) |
| What the store holds | [`stats`](#asum-stats) |
| The classes: the built-in catalogue and the estate's own | [`classes`](#asum-classes) |
| The subscriptions | [`subscriptions`](#asum-subscriptions) |

**Check** (judge whether it is right)

| You want to | Command |
|---|---|
| Check that the stored asset is what its event log says | [`verify asset`](#asum-verify-asset) |
| Check that an asset's event log is as it was written | [`verify history`](#asum-verify-history) |

**Run** (start or steer work)

| You want to | Command |
|---|---|
| Split keys off an asset into an asset of their own | [`split`](#asum-split) |

**Make & delete** (AO makes something new, or deletes it)

| You want to | Command |
|---|---|
| Delete an estate class | [`delete class`](#asum-delete-class) |
| Define an estate class beside the built-in catalogue | [`define class`](#asum-define-class) |
| Delete an identification rule | [`delete identification-rule`](#asum-delete-identification-rule) |
| Define (or replace, by name) an identification rule: two assets that hold the same value for every key of it | [`define identification-rule`](#asum-define-identification-rule) |
| Define a manufacturer of the model catalogue and the names it goes by | [`define manufacturer`](#asum-define-manufacturer) |
| Define a model of the catalogue with its part number and its specifications | [`define model`](#asum-define-model) |
| Delete a place | [`delete place`](#asum-delete-place) |
| Define a place | [`define place`](#asum-define-place) |
| Delete a subscription and what is still queued for it | [`delete subscription`](#asum-delete-subscription) |
| Define a subscription | [`define subscription`](#asum-define-subscription) |
| Unite the assets that are one by the estate's rules | [`merge`](#asum-merge) |
| Reconcile the register by the estate's rules | [`reconcile`](#asum-reconcile) |

**Change** (change something that exists)

| You want to | Command |
|---|---|
| Set attribute values of an asset, each checked against its class | [`set attributes`](#asum-set-attributes) |
| Make one source the authority for a field | [`set authority`](#asum-set-authority) |
| Set values of one facet of an asset | [`set facet`](#asum-set-facet) |

**Move data** (content in or out)

| You want to | Command |
|---|---|
| Export the register, or the assets of a class, with a facet or that filters match, as CSV | [`export assets`](#asum-export-assets) |
| Import assets of any class from a CSV table | [`import assets`](#asum-import-assets) |
| Import the handover of a building, a COBie workbook | [`import cobie`](#asum-import-cobie) |
| Deliver the register events the outbox holds to their subscriptions | [`deliver events`](#asum-deliver-events) |
| Export the model catalogue as device-type files in the layout of the NetBox library | [`export models`](#asum-export-models) |
| Import models into the catalogue from the device-type files of the NetBox library | [`import models`](#asum-import-models) |
| Take in the register of aspm or the store of asim | [`migrate`](#asum-migrate) |
| Ingest discovery output into the register | [`ingest`](#asum-ingest) |

## Look

### asum list identification-rule

**The estate's identification rules in the order they are asked, the values that say nothing**

```sh
aoex asum list identification-rule
```

Result: JSON with `rules.0.name` = `serial`. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

### asum models

**The hardware model catalogue**

```sh
aoex asum models
```

Result: JSON; its fields include `models[].manufacturer`. Tested in [`models-shared-with-the-dcim-library`](../../specs/test/cli/wf/models-shared-with-the-dcim-library.yaml).

**Only this manufacturer's models**

```sh
aoex asum models --manufacturer hpe
```

Shows: `--manufacturer`. Result: JSON with `models.0.manufacturer` = `Hewlett`. Tested in [`models`](../../specs/test/cli/wf/models.yaml).

### asum list places

**The places — sites, buildings, floors, rooms, zones — each under the one it lies**

```sh
aoex asum list places
```

Result: JSON with `1.assets` = `1`. Tested in [`places`](../../specs/test/cli/wf/places.yaml).

**The answer as text, for a person**

```sh
aoex asum list places --output text
```

Shows: `--output text`. Result: The text `Pump hall`. Tested in [`cobie-handover`](../../specs/test/cli/wf/cobie-handover.yaml).

### asum list

**The register, or the part of it with a facet, of a class, with gaps, or that filters over any field match**

```sh
aoex asum list
```

Tested in [`migrate-asim`](../../specs/test/cli/wf/migrate-asim.yaml).

**`true` = only assets that lack a facet or a required attribute their class expects**

```sh
aoex asum list --gaps true --output text
```

Shows: `--gaps true`, `--output text`. Result: The text `lacks udi`. Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

**Only assets discovery saw once and has not seen for this many days**

```sh
aoex asum list --stale 1
```

Shows: `--stale`. Result: JSON with `0.name` = `db-01`. Tested in [`register-ingest`](../../specs/test/cli/wf/register-ingest.yaml).

**Only assets of this class**

```sh
aoex asum list --class server
```

Shows: `--class`. Result: JSON with `0.name` = `web-01`. Tested in [`migrate-asim`](../../specs/test/cli/wf/migrate-asim.yaml).

**Only assets with this facet**

```sh
aoex asum list --facet physical
```

Shows: `--facet`. Result: JSON with `0.class` = `server`. Tested in [`register-ingest`](../../specs/test/cli/wf/register-ingest.yaml).

### asum show

**One asset, whole**

```sh
aoex asum show --id 4f1c9a2e
```

Result: JSON with `attributes.udi` = `(01`. Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

**The answer as text, for a person; with a serial: `manufacturer:serial` (`siemens:CT-4711`)**

```sh
aoex asum show --serial ksb:S1 --output text
```

Shows: `--serial`, `--output text`. Result: The text `feed pump`. Tested in [`migrate-aspm`](../../specs/test/cli/wf/migrate-aspm.yaml).

**Code: a register code**

```sh
aoex asum show --code aspm:P-1
```

Shows: `--code`. Result: JSON with `asset.facets.physical.place` = `hall`. Tested in [`aspm-follow`](../../specs/test/cli/wf/aspm-follow.yaml).

### asum diff

**What changed in the register between two days**

```sh
aoex asum diff --from 2027-01-01
```

Result: JSON with `changed.0.fields.0` = `facets`. Tested in [`register-as-of`](../../specs/test/cli/wf/register-as-of.yaml).

**With the later day or moment**

```sh
aoex asum diff --from 2027-01-01 --to https://hooks.example.com/assets
```

Shows: `--to`. Result: JSON; its fields include `changed[].fields.0`. Checked against the command's parameters.

### asum stats

**What the store holds**

```sh
aoex asum stats
```

Result: JSON with `assets` = `2`. Tested in [`aspm-and-discovery`](../../specs/test/cli/wf/aspm-and-discovery.yaml).

**For one tenant**

```sh
aoex asum stats --tenant acme
```

Shows: `--tenant`. Result: JSON with `assets` = `1`. Tested in [`tenants-separate`](../../specs/test/cli/wf/tenants-separate.yaml).

### asum classes

**The classes: the built-in catalogue and the estate's own**

```sh
aoex asum classes
```

Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

**The answer as text, for a person**

```sh
aoex asum classes --output text
```

Shows: `--output text`. Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

### asum subscriptions

**The subscriptions**

```sh
aoex asum subscriptions
```

Tested in [`subscriptions`](../../specs/test/cli/wf/subscriptions.yaml).

## Check

### asum verify asset

**Check that the stored asset is what its event log says**

```sh
aoex asum verify asset --id 4f1c9a2e
```

Result: JSON; its fields include `drift`, `assets[].state`. Checked against the command's parameters.

**All of them**

```sh
aoex asum verify asset --all true
```

Shows: `--all true`. Result: JSON with `drift` = `0`, `assets.0.state` = `agrees`. Tested in [`replay-agrees`](../../specs/test/cli/wf/replay-agrees.yaml).

**The answer as text, for a person**

```sh
aoex asum verify asset --id 4f1c9a2e --output text
```

Shows: `--output text`. Result: The text ` agrees `. Tested in [`replay-agrees`](../../specs/test/cli/wf/replay-agrees.yaml).

### asum verify history

**Check that an asset's event log is as it was written**

```sh
aoex asum verify history --id 4f1c9a2e
```

Result: JSON; its fields include `broken`. Checked against the command's parameters.

**All of them**

```sh
aoex asum verify history --all true
```

Shows: `--all true`. Result: JSON with `broken` = `0`. Tested in [`replay-agrees`](../../specs/test/cli/wf/replay-agrees.yaml).

## Run

### asum split

**Split keys off an asset into an asset of their own**

```sh
aoex asum split --id 4f1c9a2e --keys fqdn:ct-console.example.com
```

Result: JSON with `restored` = `true`. Tested in [`merge-split`](../../specs/test/cli/wf/merge-split.yaml).

**Switch off `--dry-run`**

```sh
aoex asum split --id 4f1c9a2e --keys fqdn:ct-console.example.com --dry-run false
```

Shows: `--dry-run false`. Result: JSON; its fields include `restored`. Tested in [`merge-split`](../../specs/test/cli/wf/merge-split.yaml).

## Make & delete

### asum delete class

**Delete an estate class**

```sh
aoex asum delete class --code plc
```

Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

### asum define class

**Define an estate class beside the built-in catalogue**

```sh
aoex asum define class \
  --code infusion-pump \
  --title 'Infusion pump' \
  --expects physical,connectivity \
  --attribute udi:text:required \
  --attribute safety-class \
  --attribute dose-ml:number
```

Shows: `--code`, `--title`, `--expects`, `--attribute`. Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

### asum delete identification-rule

**Delete an identification rule**

```sh
aoex asum delete identification-rule --name scanner-by-name
```

Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

**See what would happen, and change nothing**

```sh
aoex asum delete identification-rule --name scanner-by-name --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

### asum define identification-rule

**Define (or replace, by name) an identification rule: two assets that hold the same value for every key of it**

```sh
aoex asum define identification-rule --name serial --keys serial --priority 10
```

Shows: `--name`, `--keys`, `--priority`. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

**See what would happen, and change nothing**

```sh
aoex asum define identification-rule --name serial --keys serial --priority 10 --dry-run true
```

Shows: `--dry-run true`. Result: JSON with `would_unite.groups` = `1`. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

**Set the class**

```sh
aoex asum define identification-rule \
  --name scanner-by-name \
  --keys name,ip \
  --class ct-scanner \
  --priority 50
```

Shows: `--class`. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

### asum define manufacturer

**Define a manufacturer of the model catalogue and the names it goes by**

```sh
aoex asum define manufacturer --name demo
```

Checked against the command's parameters.

**The other names it goes by, a comma list**

```sh
aoex asum define manufacturer --name 'Hewlett Packard Enterprise' --aliases HPE,hp
```

Shows: `--aliases`. Tested in [`models`](../../specs/test/cli/wf/models.yaml).

### asum define model

**Define a model of the catalogue with its part number and its specifications**

```sh
aoex asum define model --manufacturer 'hewlett packard enterprise' --model 'ProLiant DL20 Gen10'
```

Tested in [`models`](../../specs/test/cli/wf/models.yaml).

**With a JSON or YAML file with the specifications**

```sh
aoex asum define model --manufacturer 'Dell Inc.' --model 'PowerEdge R760' --specs /srv/demo/specs
```

Shows: `--specs`. Checked against the command's parameters.

### asum delete place

**Delete a place**

```sh
aoex asum delete place --place HAL-B2
```

Tested in [`places`](../../specs/test/cli/wf/places.yaml).

### asum define place

**Define a place**

```sh
aoex asum define place --place HAL-B1 --place-kind site
```

Checked against the command's parameters.

**Under a name you choose; where it is on the map, `LATITUDE,LONGITUDE` in degrees**

```sh
aoex asum define place --place HAL --place-kind site --name 'Hall site' --coordinates 51.48,11.97
```

Shows: `--name`, `--coordinates`. Tested in [`places`](../../specs/test/cli/wf/places.yaml).

**For place kind `building`; set the parent**

```sh
aoex asum define place \
  --place HAL-B1 \
  --place-kind building \
  --name 'pump house' \
  --parent HAL \
  --aliases plnt:PH1
```

Shows: `--place-kind building`, `--parent`, `--aliases`. Tested in [`places`](../../specs/test/cli/wf/places.yaml).

**For place kind `room`**

```sh
aoex asum define place --place HAL-B1-R2 --place-kind room --name 'pump room' --parent HAL-B1
```

Shows: `--place-kind room`. Tested in [`places`](../../specs/test/cli/wf/places.yaml).

### asum delete subscription

**Delete a subscription and what is still queued for it**

```sh
aoex asum delete subscription --name to-file
```

Tested in [`subscriptions`](../../specs/test/cli/wf/subscriptions.yaml).

### asum define subscription

**Define a subscription**

```sh
aoex asum define subscription --name to-file --on created --to https://hooks.example.com/assets
```

Tested in [`subscriptions`](../../specs/test/cli/wf/subscriptions.yaml).

**Set the secret env**

```sh
aoex asum define subscription \
  --name hook \
  --on created,facet-set \
  --to https://hooks.example.com/assets \
  --secret-env ASUM_HOOK_KEY
```

Shows: `--secret-env`. Tested in [`subscriptions`](../../specs/test/cli/wf/subscriptions.yaml).

### asum merge

**Unite the assets that are one by the estate's rules**

```sh
aoex asum merge
```

Result: JSON with `groups.0.primary_name` = `CT`. Tested in [`merge-by-serial`](../../specs/test/cli/wf/merge-by-serial.yaml).

**Switch off `--dry-run`**

```sh
aoex asum merge --dry-run false
```

Shows: `--dry-run false`. Result: JSON with `groups.0.primary_name` = `CT`. Tested in [`aspm-and-discovery`](../../specs/test/cli/wf/aspm-and-discovery.yaml).

### asum reconcile

**Reconcile the register by the estate's rules**

```sh
aoex asum reconcile
```

Result: JSON with `groups.0.rule` = `serial`, `decided.0.kept` = `room`, `decided.0.kept_from` = `disc`. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

**Switch off `--dry-run`**

```sh
aoex asum reconcile --dry-run false
```

Shows: `--dry-run false`. Result: JSON; its fields include `groups[].rule`, `decided[].kept`, `decided[].kept_from`. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

## Change

### asum set attributes

**Set attribute values of an asset, each checked against its class**

```sh
aoex asum set attributes --id 4f1c9a2e --set 'udi=(01)04012345678901' --set dose-ml=2.5
```

Result: JSON with `attributes.dose-ml` = `2.5`. Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

### asum set authority

**Make one source the authority for a field**

```sh
aoex asum set authority --facet physical.place --source disc
```

Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

**See what would happen, and change nothing**

```sh
aoex asum set authority --facet physical.place --source disc --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`register-reconcile`](../../specs/test/cli/wf/register-reconcile.yaml).

### asum set facet

**Set values of one facet of an asset**

```sh
aoex asum set facet --id 4f1c9a2e --facet physical
```

Checked against the command's parameters.

**With a value, `key=value`; set the family**

```sh
aoex asum set facet \
  --id 4f1c9a2e \
  --facet data \
  --set classification=health \
  --set 'kinds=["images"]' \
  --set retention_days=3650 \
  --family docp
```

Shows: `--set`, `--family`. Result: JSON with `asset.facets.data.retention_days` = `3650`. Tested in [`facets-and-gaps`](../../specs/test/cli/wf/facets-and-gaps.yaml).

**With the values as one JSON object in the facet's own shape, merged with the `--set` values**

```sh
aoex asum set facet \
  --id 4f1c9a2e \
  --facet autonomy \
  --json '{"level": "assisted", "oversight": "operator", "safety_functions": ["dose limit"]}'
```

Shows: `--json`. Tested in [`facets-and-gaps`](../../specs/test/cli/wf/facets-and-gaps.yaml).

## Move data

### asum export assets

**Export the register, or the assets of a class, with a facet or that filters match, as CSV**

```sh
aoex asum export assets
```

Checked against the command's parameters.

**Only assets of this class**

```sh
aoex asum export assets --class pump
```

Shows: `--class`. Tested in [`csv-round-trip`](../../specs/test/cli/wf/csv-round-trip.yaml).

**Write the answer to a file**

```sh
aoex asum export assets --output-file /srv/demo/one.csv
```

Shows: `--output-file`. Tested in [`csv-round-trip`](../../specs/test/cli/wf/csv-round-trip.yaml).

### asum import assets

**Import assets of any class from a CSV table**

```sh
aoex asum import assets --file /srv/demo/one.csv
```

Tested in [`csv-round-trip`](../../specs/test/cli/wf/csv-round-trip.yaml).

**See what would happen, and change nothing**

```sh
aoex asum import assets --file /srv/demo/one.csv --dry-run true
```

Shows: `--dry-run true`. Result: JSON with `created` = `3`. Tested in [`csv-round-trip`](../../specs/test/cli/wf/csv-round-trip.yaml).

**With a JSON or YAML object renaming headers to the columns the import reads**

```sh
aoex asum import assets --file /srv/demo/foreign.csv --map /srv/demo/map.json --class pump
```

Shows: `--map`, `--class`. Tested in [`csv-round-trip`](../../specs/test/cli/wf/csv-round-trip.yaml).

### asum import cobie

**Import the handover of a building, a COBie workbook**

```sh
aoex asum import cobie --file /srv/demo/handover.xlsx --map /srv/demo/classes.json
```

Shows: `--file`, `--map`. Result: JSON with `places` = `5`. Tested in [`cobie-handover`](../../specs/test/cli/wf/cobie-handover.yaml).

**See what would happen, and change nothing**

```sh
aoex asum import cobie --file /srv/demo/handover.xlsx --map /srv/demo/classes.json --dry-run true
```

Shows: `--dry-run true`. Result: JSON with `created` = `3`. Tested in [`cobie-handover`](../../specs/test/cli/wf/cobie-handover.yaml).

**With the class of a component whose type `--map` gives none**

```sh
aoex asum import cobie --file /srv/demo/input.yaml --class pump
```

Shows: `--class`. Result: JSON; its fields include `places`, `created`, `updated`. Checked against the command's parameters.

### asum deliver events

**Deliver the register events the outbox holds to their subscriptions**

```sh
aoex asum deliver events
```

Result: JSON with `delivered` = `1`. Tested in [`subscriptions`](../../specs/test/cli/wf/subscriptions.yaml).

**See what would happen, and change nothing**

```sh
aoex asum deliver events --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`subscriptions`](../../specs/test/cli/wf/subscriptions.yaml).

### asum export models

**Export the model catalogue as device-type files in the layout of the NetBox library**

```sh
aoex asum export models --dir /srv/demo/library
```

Tested in [`models-shared-with-the-dcim-library`](../../specs/test/cli/wf/models-shared-with-the-dcim-library.yaml).

**Only this manufacturer's models**

```sh
aoex asum export models --dir /srv/demo/hpe --manufacturer hp
```

Shows: `--manufacturer`. Tested in [`models-shared-with-the-dcim-library`](../../specs/test/cli/wf/models-shared-with-the-dcim-library.yaml).

### asum import models

**Import models into the catalogue from the device-type files of the NetBox library**

```sh
aoex asum import models --files /srv/demo/files
```

Checked against the command's parameters.

### asum migrate

**Take in the register of aspm or the store of asim**

```sh
aoex asum migrate --from aspm --source /srv/demo/own.json
```

Result: JSON with `would_write` = `0`, `would_update` = `1`, `updated` = `0`. Tested in [`migrate-aspm`](../../specs/test/cli/wf/migrate-aspm.yaml).

**Real: `true` = write**

```sh
aoex asum migrate --from aspm --source /srv/demo/own.json --real true
```

Shows: `--real true`. Result: JSON with `written` = `0`, `updated` = `1`, `already_present` = `0`. Tested in [`migrate-aspm`](../../specs/test/cli/wf/migrate-aspm.yaml).

### asum ingest

**Ingest discovery output into the register**

```sh
aoex asum ingest --files /srv/demo/pump.json
```

Tested in [`estate-classes`](../../specs/test/cli/wf/estate-classes.yaml).

**Ingest discovery output into the register**

```sh
aoex asum ingest rels.json --files host-01.json
```

Checked against the command's parameters.

**For one tenant**

```sh
aoex asum ingest --files /srv/demo/web-01.json --tenant acme
```

Shows: `--tenant`. Tested in [`tenants-separate`](../../specs/test/cli/wf/tenants-separate.yaml).

**A call that ends with an error**

```sh
aoex asum ingest --files /srv/demo/odd.json
```

Shows: a call that fails. Result: The text `odd.json`. Tested in [`register-ingest`](../../specs/test/cli/wf/register-ingest.yaml).

## Without an example

- `delete policy`, `get policy`, `set policy`: the same in every family
