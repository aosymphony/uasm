---
kind: reference
topic: results
---

# ASUM results

*What a run of AO Universal Asset Management leaves behind for a person, in the three classes of results: outputs, statuses and events. ASUM declares no results of its own: it has no `specs/run/results.yaml`, and its cards carry no `results:`; what its commands leave is listed here.*

## Outputs

| Command | Result | Where |
|---|---|---|
| `ingest` | **the assets and relationships**, each with its CI record and its register record | the store |
| `set facet` | **the facet** of one asset, merged | the store |
| `merge --dry-run false` | **the united assets**: the one known longest keeps its id, every key stays as an alias | the store |
| `migrate --real true` | **aspm's register or asim's store, taken in** | the store |
| `merge`, `migrate` (dry run, the default) | **the report**: read, would write, would update, already present, merged, conflicts | stdout |
| `show`, `list`, `classes`, `stats` | **the answer** | stdout (`--output json\|text`) |

- The store: `$AO_ASUM_STORAGE_REGISTER`, else `$AO_DATA/asum/asum.redb`, or `--store` ([`configs.md`](configs.md)).
- Every write is one transaction: all of it lands, or none of it.
- `aoex asum list results` lists what the family's runs recorded; a run of an ASUM card records no result unless a step registers one.

## Statuses

- **the gaps** — the assets that lack a facet their class expects (`list --gaps true`, `show`).
- **the conflicts** of a merge or a migration — every field where two assets held a different value.
- **the store's counts** — assets, relationships, aliases, events, gaps (`stats`).

## Events

- **The event log** — every change of an asset is an event `{seq, at, family, what, data}`, append-only; `data.by` names the account.
- The kinds: [assets](assets.md) §3 — `created`, `refreshed`, `facet-set`, `merged`, `retired`, `migrated` and more, and aspm's (`acquired`, `moved`, `transferred`, `revalued`, `state-changed`, `retired`, `disposed`).
- `aoex asum show` reads an asset's history, the events of the assets merged into it included.
- Every run's messages (Results → Messages), each with its message id (`ASUM<NNNN><S|I|W|E>`, catalogue `specs/msgs/messages.yaml`).
