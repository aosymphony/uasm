---
kind: reference
topic: scripts
---

# UASM scripts

*The shell entry point of AO Universal Asset Management. The commands themselves are in [`commands.md`](commands.md).*

## The entry point

- `scripts/aoex.sh` — the family's one shell entry point over every developer verb: `run`, `install`, `uninstall`, `verify`, `generate`, `list`, `example`, `test`.
- It delegates to the fleet driver in `ao-ao/scripts`; every argument passes through.

```sh
scripts/aoex.sh uasm install host             # install the family on this host
scripts/aoex.sh uasm verify host              # every installed file as written
scripts/aoex.sh uasm example --list           # the examples this family ships
scripts/aoex.sh uasm example one-register     # run one
```

- The host install lays down `bin man scripts specs docs test example` (`INSTALL_STEPS` in `specs/deploy/host/repo.conf`).

## No shell forms of the cards

- `scripts/aoex.sh` is the only script: UASM has no `scripts/wf/`.
- Its eight cards (`specs/run/wf/base/`: `ingest`, `show`, `list`, `facet`, `classes`, `merge`, `migrate`, `stats`) run on the workflow engine, or as the compiled command (`UASM_COMPILED=1`); there is no standalone shell form of them for a host without the engine.

## The example

- `specs/example/wf/one-register.yaml` — a runnable workflow in a throwaway store: pasm's register taken in (`migrate`), a discovered CT console ingested, both joined by their serial (`merge`), the scanner's gaps shown (`show`, `list --gaps`), the store counted (`stats`).
- Its fixtures: `specs/example/fixtures/pasm-assets.json`, `specs/example/fixtures/ct-console.json`.

## No provisioning scripts

- UASM has no `specs/provision/`: it provisions no provider ([`providers.md`](providers.md)).
