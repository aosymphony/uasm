---
kind: reference
topic: policies
---

# ASUM policies

*The stored, named parameters of AO Universal Asset Management. ASUM's parameter policies are the fleet policy (clap `policy-lib`), the same model, store and precedence as in [every family](../../../ao/docs/md/policies.md#parameter-policies-in-every-family). ASUM has no entry policies and no governance file of its own.*

## Parameter policies

- A policy may be set for every command that takes parameters; `aoex asum set policy --help` lists the commands and the parameters of each, and names the ones that are never stored.
- A policy holds one value per parameter: a repeatable one such as `--where` once.

```sh
# discovery's files ingested into a site's own store, under a name
aoex asum set policy --command ingest --name site-a --family disc --store /srv/asum/site-a.redb --output text
aoex asum ingest --policy site-a --files /srv/disc/out/assets.json

aoex asum get policy --command ingest --name site-a

# a saved query: the servers that hold secret data
aoex asum set policy --command list --name secret-servers --class server --where data.classification=secret
aoex asum list --policy secret-servers
```

- `set policy`, `get policy` and `delete policy` are the shared router's commands, each with its card.

## The rules the register keeps

These are the register's own, not stored policies:

| Rule | Where |
|---|---|
| which facets and attributes a class expects | the built-in class catalogue and the estate's classes (`aoex asum classes`, `aoex asum define class`) |
| an empty value never overwrites a value | `set facet`, `ingest` |
| in a merge, the asset known longest keeps its id | `merge`, `migrate` |
| `merge` and `migrate` are dry runs unless told to write | `--dry-run false`, `--real true` |
| a changing command needs the `change` permission on an estate with accounts | the roles file of the account plane ([`usrm/docs/md/policies.md`](../../../usrm/docs/md/policies.md)) |
