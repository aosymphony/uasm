---
kind: reference
topic: policies
---

# ASUM policies

*The stored, named parameters of AO Universal Asset Management. ASUM's parameter policies are the fleet policy (clap `policy-lib`), the same model, store and precedence as in [every family](../../../ao/docs/md/policies.md#parameter-policies-in-every-family). ASUM has no entry policies and no governance file of its own.*

## Parameter policies

- The commands a policy may be set for: `classes`, `ingest`, `list`, `merge`, `migrate`, `set facet`, `show`, `stats`.
- One parameter is never stored: `migrate`'s `--source`.

```sh
# discovery's files ingested into a site's own store, under a name
aoex asum set policy --command ingest --name site-a --family disc --store /srv/asum/site-a.redb --output text
aoex asum ingest --policy site-a --files /srv/disc/out/assets.json

aoex asum get policy --command ingest --name site-a

# a saved query: the secret data assets of one manufacturer
aoex asum set policy --command list --name secret-siemens --where data.classification=secret --where physical.manufacturer=siemens
aoex asum list --policy secret-siemens
```

- ASUM ships no policy cards: `set policy` and `get policy` are the shared router's commands.

## The rules the register keeps

These are the register's own, not stored policies:

| Rule | Where |
|---|---|
| which facets and attributes a class expects | the built-in class catalogue and the estate's classes (`aoex asum classes`, `aoex asum define class`) |
| an empty value never overwrites a value | `set facet`, `ingest` |
| in a merge, the asset known longest keeps its id | `merge`, `migrate` |
| `merge` and `migrate` are dry runs unless told to write | `--dry-run false`, `--real true` |
| a changing command needs the `change` permission on an estate with accounts | the roles file of the account plane ([`user/docs/md/policies.md`](../../../usrm/docs/md/policies.md)) |
