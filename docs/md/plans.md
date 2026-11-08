---
kind: reference
topic: plans
---

# UASM plans

*What AO Universal Asset Management will run, and when — as the workflow engine plans it. UASM ships no plan of its own; its scheduled ingests and merges stand in the engine's plan with every other family's ([`ao-wfen/docs/md/plans.md`](../../../ao-wfen/docs/md/plans.md)).*

## The plan

```sh
aoex wfen plan --hours 24                  # what runs in the next 24 hours, with its expected end
aoex wfen plan --project <project>         # one project's runs, to its end
```

- Each planned run: the command (`uasm ingest`, `uasm merge`), its planned start, its expected end (from the runs before it), the resources it books.
- GUI: Plans → Definitions (the Gantt), Plans → Schedule map, Plans → Projects, Plans → Work (manual steps waiting for a person).

## Projects

- Bringing the registers of pasm and iasm into the one register is a **project**: its families (`uasm`, `pasm`, `iasm`), a start, an end and its milestones.
- Its automated steps are UASM commands: `migrate --from pasm` and `migrate --from iasm` as dry runs, then with `--real true`, then `merge`, then `list --gaps true`.
- Its manual steps — "read the dry run's report", "resolve the merge conflicts" — are `work:` steps planned in `ao-proj` and run on the workflow engine ([`ao-proj/docs/md/commands.md`](../../../ao-proj/docs/md/commands.md)).

## The gaps

- `aoex uasm list --gaps true` lists every asset that lacks a facet its class expects: the register's own to-do list.
- `aoex uasm facet set` closes a gap; who does it, and by when, is a project's manual work, not a UASM object.
