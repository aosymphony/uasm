---
kind: reference
topic: plans
---

# ASUM plans

*What AO Universal Asset Management will run, and when — as the workflow engine plans it. ASUM ships no plan of its own; its scheduled ingests and merges stand in the engine's plan with every other family's ([`wfen/docs/md/plans.md`](../../../wfen/docs/md/plans.md)).*

## The plan

- Each planned run: the command (`asum ingest`, `asum merge`), its planned start, its expected end (from the runs before it), the resources it books.
- `aoex wfen plan`, what a planned run shows and the Plans windows: [the plan](../../../ao/docs/md/plans.md#the-plan).

## Projects

- Bringing the registers of aspm and asim into the one register is a **project**: its families (`asum`, `aspm`, `asim`), a start, an end and its milestones.
- Its automated steps are ASUM commands: `migrate --from aspm` and `migrate --from asim` as dry runs, then with `--real true`, then `merge`, then `list --gaps true`.
- Its manual steps — "read the dry run's report", "resolve the merge conflicts" — are `work:` steps planned in `ao-proj` and run on the workflow engine ([`proj/docs/md/commands.md`](../../../../cl/proj/docs/md/commands.md)).

## The gaps

- `aoex asum list --gaps true` lists every asset that lacks a facet its class expects: the register's own to-do list.
- `aoex asum set facet` closes a gap; who does it, and by when, is a project's manual work, not a ASUM object.
