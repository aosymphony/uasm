---
kind: reference
topic: schedules
---

# UASM schedules

*When AO Universal Asset Management's commands run. UASM ships no schedule of its own (no `specs/run/schedules/`, no card with `scheduled:`): a verb runs when you start it, schedule it or an event triggers it, with the workflow engine's schedules, calendars and triggers ([`ao-wfen/docs/md/schedules.md`](../../../ao-wfen/docs/md/schedules.md)).*

## Scheduling a UASM command

```sh
# discovery's nightly output into the register
aoex uasm ingest --files /srv/disc/out/assets.json --save-command disc-nightly --schedule 'daily 03:00'

# unite the assets that share a serial, every Sunday
aoex uasm merge --dry-run false --save-command merge-weekly --schedule 'weekly Sun 04:00'
```

- `--save-command NAME` stores the call with its values as a **stored command**, run by its name: `aoex uasm disc-nightly`.
- `--schedule S` binds it to a schedule: a schedule object's name, or a calendar expression (`daily 02:00`, `mon-fri 18:30`, a cron).
- Both flags are the shared router's; UASM's verbs go through it.
- A scheduled call must name every parameter it needs, on the call or in its policy: nobody answers at the scheduled time.
- The schedule-map form: `aoex wfen schedule map assign --family uasm --command stats --schedule nightly-0200`.

## Who runs a scheduled command

- On an estate with accounts, a changing verb (`ingest`, `facet set`, `merge --dry-run false`, `migrate --real true`) needs the caller's session (`AO_SESSION`) and the `change` permission; without a session it is refused (`UASM9010E`).
- On an estate without accounts the caller is `AO_USER`, else `USER`.

## What is not scheduled

- `migrate` takes in pasm's register or iasm's store once; a second real run writes nothing.
- `merge` runs as a dry run unless `--dry-run false`: a scheduled merge that should write says so.

## Starting on an event

- A discovery run ending, or a file landing, is a workflow-engine trigger (`condition`, `file`): it starts `uasm ingest` ([`ao-wfen/docs/md/schedules.md`](../../../ao-wfen/docs/md/schedules.md), Triggers).

## In the GUI

- Schedules → Time → Schedule list, Timeframes: the schedules a UASM command is bound to.
- Schedules → Calendars: the days they may fire on.
- Schedules → Events → Triggers: event starts.
- Plans → Schedule map: which UASM command runs on which schedule.
