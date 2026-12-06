---
kind: reference
topic: commands
---

# uasm commands — the command reference

## Every verb of `aoex uasm`, its flags and what it answers

*Consumers: operators, workflow authors*

**aomation GmbH**

*Reference document*

Every verb takes `--store STORE` (empty = `$AO_UASM_STORAGE_REGISTER`, else `$AO_DATA/uasm/uasm.redb`) and `--output json|text` (default `json`).
Every verb has its card under `specs/run/wf/base/<verb>.yaml`.
The man pages are `cli/man/aoex-uasm-<verb>.1`.

| verb | group | changes the store | the account gate |
|---|---|---|---|
| `ingest` | record | yes | yes |
| `show` | survey | no | no |
| `list` | survey | no | no |
| `set facet` | record | yes | yes |
| `classes` | survey | no | no |
| `merge` | record | with `--dry-run false` | with `--dry-run false` |
| `migrate` | transfer | with `--real true` | with `--real true` |
| `stats` | survey | no | no |
| `serve` | operate | through the activities it starts | per activity |

## ingest

```
aoex uasm ingest [--family disc] --files FILES…
```

- Each file is an asset, a relationship, or a list of assets (fndn-asset-entity JSON).
- Relationships are applied after all assets.
- The call is one write transaction: all of it lands, or none of it (`UASM1111E`).
- A new asset gets a `created` event in the name of `--family`.
- Answers the counts ingested and what the store holds (`UASM1001S`).

## show

```
aoex uasm show (--id HEX | --code NS:CODE | --serial MFR:SERIAL)
```

- Exactly one of the three (`UASM1103E`).
- `--id` takes the whole id or its first hex digits; an ambiguous prefix is refused (`UASM1102E`).
- Answers the asset, its class and class title, its facets, its gaps (null for a class outside the catalogue) and its history.
- The history holds the events of the asset and of every asset merged into it; an event of a merged asset names it in `asset`.
- `evidence`: one row per writer of each facet — the facet, the family, when, the confidence and the `source` (the URI the writer read it from; empty when it did not say); the text form lists them under the asset.
- `reviews`: the asset's reviews (open and decided) — values a feeder brought that contradict another family's and were held back (section 5a of architecture.md).

## list

```
aoex uasm list [--facet FACET] [--class CLASS] [--gaps true]
```

- `--facet` keeps the assets with the facet (stored, or implied by an old kind).
- `--class` keeps the assets of the class.
- `--gaps true` keeps the assets that lack a facet their class expects.
- Answers one row per asset: id, name, class, facets, gaps.

## set facet

```
aoex uasm set facet --id HEX --facet FACET [--set KEY=VALUE]… [--json OBJECT] [--family uasm] [--confidence 1.0]
```

- `--set` gives one value; repeat it; a dotted key reaches inside (`meters.hours=120`).
- A `--set` value that reads as JSON (a number, true/false, a list) is taken as JSON; anything else is a string.
- `--json` gives the values as one object in the facet's own shape; `--set` values win over it.
- The values are merged into the facet, or the facet is added.
- The write is evidence from `--family` with `--confidence`.
- A value that does not fit the facet is refused and nothing changes (`UASM1108E`).
- Appends a `facet-set` event (`UASM1010S`).

## classes

```
aoex uasm classes
```

- Answers the built-in catalogue: code, title and the facets each class expects.

## merge

```
aoex uasm merge [--dry-run true|false]
```

- Groups the assets that share a serial; the asset known longest keeps its id.
- `--dry-run true` (the default) reports the groups and their conflicts and changes nothing (`UASM1020I`).
- `--dry-run false` merges them in one write transaction (`UASM1021S`).
- Every conflicting field is a warning (`UASM1022W`); the kept asset's value stays.

## migrate

```
aoex uasm migrate --from pasm|icas --source PATH [--real true|false]
```

- `--from pasm`: `--source` is pasm's `assets.json`.
- `--from icas`: `--source` is icas's `icas.redb`.
- `--real false` (the default) is a dry run (`UASM1030I`); `--real true` writes (`UASM1031S`).
- A second real run writes nothing: what is there counts as `already_present`.
- The source is never changed.
- Every merge with a stored asset is reported (`UASM1033I`), every conflict is a warning (`UASM1032W`).
- A source that cannot be read is refused (`UASM1110E`).

## stats

```
aoex uasm stats
```

- Answers the counts of assets, relationships, identity aliases, events and assets with gaps, and the counts by class and by facet.

## serve — the REST API

```
aoex uasm serve [--listen ADDR]
```

- THE REST API of uasm ([`ao/docs/md/rest-api.md`](../../../ao/docs/md/rest-api.md)): its activities over HTTP under `/api/v1/uasm`.
- List and describe the activities, start one (`POST`, body `{param: value}`, `202` + `Location`), follow its runs, read the OpenAPI 3.1 document.
- An ao-user Bearer session; the same permissions and the same account gate as the command line.
- `--listen ADDR`: default `127.0.0.1:` the family's port of `$AO_DATA/ao/fgui-ports.map` + 100.
- The shared router's verb: not in `cli.yaml`, no card.
