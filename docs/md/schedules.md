---
kind: reference
topic: schedules
---

# ASUM schedules

*When AO Universal Asset Management's commands run. ASUM ships no schedule of its own (no `specs/run/schedules/`, no card with `scheduled:`): a command runs when you start it, schedule it or an event triggers it, with the workflow engine's schedules, calendars and triggers ([`wfen/docs/md/schedules.md`](../../../wfen/docs/md/schedules.md)).*

## Scheduling a ASUM command

```sh
# discovery's nightly output into the register
aoex asum ingest --files /srv/disc/out/assets.json --save-command disc-nightly --schedule 'daily 03:00'

# unite the assets that share a serial, every Sunday
aoex asum merge --dry-run false --save-command merge-weekly --schedule 'weekly Sun 04:00'
```

- `--save-command NAME` stores the call with its values as a **stored command**, run by its name: `aoex asum disc-nightly`.
- Stored commands, `--schedule`, what a scheduled call must name, calendars and triggers: [scheduling a command of any family](../../../ao/docs/md/schedules.md#scheduling-a-command-of-any-family).
- Both flags are the shared router's; ASUM's commands go through it.
- The schedule-map form: `aoex wfen schedule map assign --family asum --command stats --schedule nightly-0200`.

## Who runs a scheduled command

- On an estate with accounts, a changing command (`ingest`, `set facet`, `merge --dry-run false`, `migrate --real true`) needs the caller's session (`AO_SESSION`) and the `change` permission; without a session it is refused (`ASUM9010E`).
- On an estate without accounts the caller is `AO_USER`, else `USER`.

## What is not scheduled

- `migrate` takes in aspm's register or asim's store; a real run over an unchanged source writes nothing, and a further run from aspm brings its assets up to date.
- `merge` runs as a dry run unless `--dry-run false`: a scheduled merge that should write says so.

## Starting on an event

- A discovery run ending, or a file landing, is a workflow-engine trigger (`condition`, `file`): it starts `asum ingest` ([`wfen/docs/md/schedules.md`](../../../wfen/docs/md/schedules.md), Triggers).

## In the GUI

- The schedule windows, the same in every family: [in the GUI](../../../ao/docs/md/schedules.md#in-the-gui).
