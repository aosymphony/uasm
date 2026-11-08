---
kind: reference
topic: configs
---

# UASM configs

*The files, environment variables and settings AO Universal Asset Management reads, and where its state lives. Its settings catalogue is `specs/configs/settings.yaml` (`aoex cfgs help uasm`, the Configuration window).*

## The store

The register is one redb file, chosen in this order:

| Order | Source |
|---|---|
| 1 | `--store <path>` on the verb (every verb takes it) |
| 2 | `AO_UASM_STORE` in the environment |
| 3 | `AO_UASM_STORE` in `$AO_HOME/config/uasm/uasm.env` (the setting `uasm.store`) |
| 4 | `$AO_DATA/uasm/uasm.redb` |

- An empty `--store ""` means the default, so a card and a bare call agree.
- A reading verb on a store that does not exist reads an empty store and does not create the file.

## Settings

| Key | File | Variable | Effect |
|---|---|---|---|
| `uasm.store` | `$AO_HOME/config/uasm/uasm.env` | `AO_UASM_STORE` | the register every verb opens by default, and the default of iasm and pasm when they write into it |
| `uasm.runs.wl-launch` | `$AO_HOME/config/uasm/runs.env` | `AO_UASM_WL_LAUNCH` | how a run of uasm reaches wlen: default · daemon · spawn |
| `uasm.runs.wl-fast` | `$AO_HOME/config/uasm/runs.env` | `AO_UASM_WL_FAST` | whether wlen runs uasm's steps fast: default · yes · no |

- A value in the process environment wins over the file.

## Environment variables

| Variable | Read by | Effect |
|---|---|---|
| `AO_UASM_STORE` | the CLI | the store |
| `AO_DATA` | the CLI | the data root: the default store, the account store (default `/dat/ao`) |
| `AO_USERS_FILE` | the account gate | the account plane's users file; accounts are enrolled when it holds `[[users]]` |
| `AO_SESSION` | the account gate | the caller's session; required for a changing verb on an estate with accounts |
| `AO_USER`, `USER` | the account gate | the caller on an estate without accounts (else `operator`) |
| `UASM_COMPILED` | the shared router | run the compiled command, not its card |
| `UASM_WF_DIR`, `AO_WF_DIR` | the shared router | where the cards are looked up first; then `./specs/run/wf` and the installed tree |

- The roles file and the session key are the account plane's ([`ao-user/docs/md/configs.md`](../../../ao-user/docs/md/configs.md)).

## The files it reads

| File | Read by |
|---|---|
| the asset and relationship JSON files (fndn-asset-entity) | `ingest --files` |
| pasm's `assets.json` (`$AO_DATA/pasm/<env>/assets.json`) | `migrate --from pasm --source`, only read |
| iasm's `iasm.redb` (`$AO_DATA/iasm/iasm.redb`) | `migrate --from iasm --source`, a copy is opened |

## Other state

- `$AO_DATA/uasm/policies/` — the parameter policies ([`policies.md`](policies.md)).
- The message catalogue `specs/msgs/messages.yaml` is compiled into the binary.

## The deploy settings

- `specs/deploy/host/repo.conf` — `FAMILY=uasm`, `BINS="aoex-uasm"`, `INSTALL_STEPS="bin man scripts specs docs test example"`, `CLASS=product`.
- UASM runs no daemon: no unit, no container manifest.
