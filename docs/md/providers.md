---
kind: reference
topic: providers
---

# UASM providers

*The outside systems AO Universal Asset Management works with. UASM keeps no provider catalogue of its own (no `specs/provision/providers.yaml`, no `specs/providers/`) and provisions nothing: the register is fed by other AO families, and its store is an embedded file.*

## Who feeds the register

| Feeder | How | Command |
|---|---|---|
| `disc` — discovery | streams its findings into the register through `StreamingSink<UasmStore>`; its JSON output is ingested | `aoex uasm ingest --files …` (`--family disc`, the default) |
| `pasm` — the physical assets | writes its assets, events and records into the register; its old register file is taken in once | `aoex uasm migrate --from pasm --source <assets.json>` |
| `iasm` — the ICT assets | ingests discovery output into the register; its old store is taken in once | `aoex uasm migrate --from iasm --source <iasm.redb>` |

- A feeder writes a whole change as one transaction (`UasmStore::atomically`).
- The outside systems the assets are found on — hosts, networks, storage arrays, vendor consoles — are discovery's providers, not UASM's ([`ao-disc/docs/md/commands.md`](../../../ao-disc/docs/md/commands.md)).

## Where its state is kept

- One redb file: `$AO_UASM_STORE`, else `$AO_DATA/uasm/uasm.redb`; `--store` on every verb ([`configs.md`](configs.md)).
- The store's backend is the fndn `KvStore`: the embedded redb by default; the library takes any other kv backend, the CLI opens redb only.

## The account plane

- A changing verb asks `user-lib` for its caller: the users file and the session key of the account plane ([`ao-user/docs/md/configs.md`](../../../ao-user/docs/md/configs.md)).
