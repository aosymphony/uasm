---
kind: reference
topic: providers
---

# ASUM providers

*The outside systems AO Universal Asset Management works with. ASUM keeps no provider catalogue of its own (no `specs/provision/providers.yaml`, no `specs/providers/`) and provisions nothing: the register is fed by other AO families, and its store is an embedded file.*

## Who feeds the register

| Feeder | How | Command |
|---|---|---|
| `disc` — discovery | streams its findings into the register through `StreamingSink<AsumStore>`; its JSON output is ingested | `aoex asum ingest --files …` (`--family disc`, the default) |
| `aspm` — the physical assets | keeps its own register file; its assets, events and records are taken in from it, after every write where the trigger `aspm-follow` is armed | `aoex asum migrate --from aspm --source <register.json>` |
| `asim` — the ICT assets | ingests discovery output into the register; its old store is taken in once | `aoex asum migrate --from asim --source <asim.redb>` |

- A feeder writes a whole change as one transaction (`AsumStore::atomically`).
- The outside systems the assets are found on — hosts, networks, storage arrays, vendor consoles — are discovery's providers, not ASUM's ([`disc/docs/md/commands.md`](../../../disc/docs/md/commands.md)).

## Where its state is kept

- One redb file: `$AO_ASUM_STORAGE_REGISTER`, else `$AO_DATA/asum/asum.redb`; `--store` on every command ([`configs.md`](configs.md)).
- The store's backend is the fndn `KvStore`: the embedded redb by default; the library takes any other kv backend, the CLI opens redb only.

## The account plane

- A changing command asks `usrl-lib` for its caller: the users file and the session key of the account plane ([`usrm/docs/md/configs.md`](../../../usrm/docs/md/configs.md)).
