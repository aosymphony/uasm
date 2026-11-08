---
kind: reference
topic: policies
---

# UASM policies

*The stored, named parameters of AO Universal Asset Management. UASM's parameter policies are the fleet policy (ao-clap `policy-lib`), the same model, store and precedence as [pkmg's](../../../ao-pkmg/docs/md/policies.md). UASM has no entry policies and no governance file of its own.*

## Parameter policies

A parameter policy is one command's parameters with their values, under a name.

- A policy is keyed by command and name.
- The commands a policy may be set for: `classes`, `facet`, `ingest`, `list`, `merge`, `migrate`, `show`, `stats`.
- Every command has its **default policy**, named like the command: its parameters that have a default, with their defaults; `default` is an alias of it.
- Every call takes its command's default policy unless it names another (`--policy P`) or none (`--policy none`).
- A parameter given on the call overrides the policy's value (a warning says so).
- One parameter is never stored: `migrate`'s `--source`.

```sh
# discovery's files ingested into a site's own store, under a name
aoex uasm policy set --command ingest --name site-a --family disc --store /srv/uasm/site-a.redb --output text
aoex uasm ingest --policy site-a --files /srv/disc/out/assets.json

aoex uasm policy get                                   # every stored policy
aoex uasm policy get --command ingest --name site-a
```

- `aoex uasm policy set --help --command C` lists every parameter a policy of C may hold.
- UASM ships no policy cards: `policy set` and `policy get` are the shared router's verbs.

## Storage

- `$AO_DATA/uasm/policies/<command>/<name>.yaml` — a command's policies, the current version.
- `$AO_DATA/uasm/policies/<command>/versions/<name>.<n>.yaml` — every version set, kept.

## The rules the register keeps

These are the register's own, not stored policies:

| Rule | Where |
|---|---|
| which facets a class expects | the built-in class catalogue (`aoex uasm classes`); an estate's own classes are not stored |
| an empty value never overwrites a value | `facet set`, `ingest` |
| in a merge, the asset known longest keeps its id | `merge`, `migrate` |
| `merge` and `migrate` are dry runs unless told to write | `--dry-run false`, `--real true` |
| a changing verb needs the `change` permission on an estate with accounts | the roles file of the account plane ([`ao-user/docs/md/policies.md`](../../../ao-user/docs/md/policies.md)) |
