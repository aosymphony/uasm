---
kind: reference
topic: policies
---

# UASM policies

*The stored, named parameters of AO Universal Asset Management. UASM's parameter policies are the fleet policy (ao-clap `policy-lib`), the same model, store and precedence as in [every family](../../../ao/docs/md/policies.md#parameter-policies-in-every-family). UASM has no entry policies and no governance file of its own.*

## Parameter policies

- The commands a policy may be set for: `classes`, `ingest`, `list`, `merge`, `migrate`, `set facet`, `show`, `stats`.
- One parameter is never stored: `migrate`'s `--source`.

```sh
# discovery's files ingested into a site's own store, under a name
aoex uasm set policy --command ingest --name site-a --family disc --store /srv/uasm/site-a.redb --output text
aoex uasm ingest --policy site-a --files /srv/disc/out/assets.json

aoex uasm get policy --command ingest --name site-a
```

- UASM ships no policy cards: `set policy` and `get policy` are the shared router's verbs.

## The rules the register keeps

These are the register's own, not stored policies:

| Rule | Where |
|---|---|
| which facets a class expects | the built-in class catalogue (`aoex uasm classes`); an estate's own classes are not stored |
| an empty value never overwrites a value | `set facet`, `ingest` |
| in a merge, the asset known longest keeps its id | `merge`, `migrate` |
| `merge` and `migrate` are dry runs unless told to write | `--dry-run false`, `--real true` |
| a changing verb needs the `change` permission on an estate with accounts | the roles file of the account plane ([`user/docs/md/policies.md`](../../../usrm/docs/md/policies.md)) |
