---
kind: analysis
---

# UASM gap analysis

## The one asset register — the uasm scope of the ictp analysis

*Consumers: product management and sales engineering for uasm, uasm's engineering roadmap*

**aomation GmbH — November 2026**

*Analysis document*

This document is the **uasm scope** of the ICT management analysis — [`ao-ictp/docs/md/gap-analysis.md`](../../../ao-ictp/docs/md/gap-analysis.md).

- That analysis compares AO's ICT side with ServiceNow, Flexera, BMC Helix, Ivanti Neurons and Jira Service Management, and grades every competitor cell against current vendor documentation; its sources (§5) hold for the rows here.
- This document keeps the register rows with the same grades, the register's own capabilities, and the standard row groups for uasm.
- The physical side of the register (pasm on uasm) is graded in [`ao-eamp/docs/md/gap-analysis.md`](../../../ao-eamp/docs/md/gap-analysis.md).

## 1. The register rows of the ictp analysis

| # | Capability | AO | ServiceNow | Flexera | BMC | Ivanti | JSM |
|---|---|---|---|---|---|---|---|
| I3 | Asset record and CI are ONE record (no asset-to-CI synchronisation between two tables/records) | **full** | missing | to verify | to verify | full | full |
| I4 | Agentless discovery feeding the CMDB (servers, storage, network) | **partial** (with disc) | full† | full | full† | partial | full† |
| I5 | Identification and reconciliation (de-duplication of discovered CIs, merging) | **partial** | full | full | partial | partial | full† |
| I6 | Re-discovery keeps management data (owner, lifecycle state) — source precedence / attribute authority | **full** | full | to verify | to verify | partial | full† |
| I13 | Ageing / stale-CI detection (not seen for N days) | **full** | full | to verify | to verify | full | partial |

What the AO cells rest on:

| # | AO | Evidence |
|---|---|---|
| I3 | full | `aoex uasm ingest` (and `aoex iasm ingest`, which writes through it) stores the asset under one content-addressed id in one transaction of the one register (`$AO_DATA/uasm/uasm.redb`); isvf and iasf still open stores of their own unless pointed at the register |
| I4 | partial | disc streams into the register (`--one-store`) and its output files are ingested; no discovery feed is shipped as a schedule, and the collectors are mostly mock-tested (the disc analysis) |
| I5 | partial | content-addressed `AssetId`, identity index, aliases; `aoex uasm merge` unites assets that share a serial (dry run by default, conflicts reported, the asset known longest keeps its id); no identification rules beyond the identity keys, no unmerge |
| I6 | full | the register record is written only if absent; class and facets merged on re-ingest, the newer value winning; scenario `register-ingest` |
| I13 | full | `aoex uasm list --stale DAYS`: the assets whose newest discovery event (disc, iasm) is older; every row carries `last_seen`; an asset no discovery saw is never stale |

## 2. The register's own capabilities

| # | Capability | AO |
|---|---|---|
| R1 | Relationships listed, added and removed by an operator | **partial** — `aoex uasm relate\|unrelate\|relations`, each change an event on the from-asset, and `show` returns the relationships; the Assets window does not show them |
| R2 | Class set per asset; a site class catalogue beside the built-in one | **missing** — `set_class` exists in the store, no verb calls it; `classes` is the built-in catalogue of 14 classes |
| R3 | Lifecycle state per asset (planned … disposed) and a list by state | **missing** — the state machine is iasf's, in iasf's own store |
| R4 | Bulk import (CSV/spreadsheet with a column mapping) and export (CSV, JSON) | **missing** — `ingest` reads fndn asset documents only; `list` is the only export |
| R5 | History of every change, never edited | **full** — the event log per asset (`uasm.events`), merged assets keep theirs; `show` returns it |
| R6 | Data-quality gaps (a facet the class expects is missing) | **full** — `list --gaps true`, `show` names the gaps per asset |
| R7 | Writes from the GUI | **missing** — the Assets window lists and shows; a change needs the command line or the generic command window |

## 3. The standard row groups

### 3.1 Notification and alert destinations — group N

| # | Capability | AO |
|---|---|---|
| N1 | Email (SMTP) notifications | **partial** — `smtp` channel; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N2 | Generic outbound webhook (JSON POST) | **partial** — `webhook` channel, HMAC-signed; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N3 | Slack | **partial** — `chat` channel `flavor = slack`; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N4 | Microsoft Teams | **partial** — `chat` channel `flavor = teams`; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N5 | Mattermost | **partial** — `chat` channel `flavor = mattermost`; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N6 | Google Chat | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N7 | Matrix | **partial** — `matrix` channel; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N8 | Rocket.Chat | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N9 | Discord | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N10 | Telegram | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N11 | PagerDuty | **partial** — `pagerduty` channel, Events API v2; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N12 | Opsgenie / Jira Service Management alerts | **partial** — `opsgenie` channel; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N13 | Splunk On-Call (VictorOps) | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N14 | SMS | **partial** — `sms` channel, Twilio or AWS SNS; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N15 | Mobile push (ntfy, Gotify, own app) | **partial** — `ntfy` and `gotify` channels; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N16 | Prometheus Alertmanager | **partial** — `alertmanager` channel; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N17 | Syslog / CEF | **partial** — `syslog` channel, RFC 5424, CEF option; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N18 | Splunk HEC (HTTP Event Collector) | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N19 | SNMP trap | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N20 | ServiceNow incident | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N21 | Jira issue | **missing** — the notifier (ntfr) has no such destination; only the generic webhook |
| N22 | Own incident record (AO: an isvf incident; elsewhere: the product's own incident or ITSM module) | **partial** — the `isvf-incident` channel opens an isvf incident; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N23 | Routing per family or area, event, severity and job | **partial** — routes per family in `$AO_HOME/config/<family>/notify.toml` over the ao defaults; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N24 | Escalation and on-call (time-based levels, on-call rotas) | **partial** — on-call only through PagerDuty or Opsgenie; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N25 | Acknowledge / resolve back (two-way with the target) | **partial** — resolve at PagerDuty, Opsgenie, Alertmanager and isvf; no acknowledgement read back; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |
| N26 | Throttling / de-duplication of notifications | **partial** — per-route suppression window and dedup key; only a failed run's notice (`wfen.run.failed`): uasm raises no events of its own (a new asset with gaps, a merge, a migration) |

### 3.2 Extensibility / user exits — group UX

| # | Capability | AO |
|---|---|---|
| UX1 | Named, documented exit points at moments of the product's operations (before, after, on failure) | **partial** — every activity has `uasm.<activity>.before`, `.after`, `.failed`, listed by `aoex uasm exits points` and fired by the ao-clap router around a call from a shell; `specs/exits/exits.yaml` declares the register's writers (ingest, merge, migrate, facet set) with their context; a call under an engine fires nothing |
| UX2 | A no-code exit: an existing operation, job or workflow of the product attached to an exit point, with its parameters | **full** — `aoex uasm exits attach` with `run:`, `policy:` or `card:` with `params:` |
| UX3 | Conditions on when an exit fires (policy or job, outcome, time window, fields) | **partial** — `when:` on policies, commands, outcome and fields; no time window, calendar or account condition |
| UX4 | A `before` exit can veto the operation, with a message the operator sees | **full** — the router blocks the call at a point declared `veto: true` (exit 4, `UASM8110E`); uasm declares `uasm.ingest.before`, `uasm.merge.before`, `uasm.migrate.before` and `uasm.facet.set.before` as veto points |
| UX5 | The exit is governed like the work itself: rights to attach it, approval by a second person, an audit record, its own run record, retries, timeout | **partial** — one history line per exit, each exit a normal run of its family, a 15-minute timeout, the loop guard; no rights or four eyes on attaching, no retries |
| UX6 | Script exit (shell, PowerShell, Python) with a timeout | **missing** — script exits are not built |
| UX7 | Script exit isolated: sandbox, resource limits, network and file-system restrictions | **missing** — no script exits |
| UX8 | Exits configured as data in layers (estate-wide and per product), through GUI, CLI and API | **partial** — attachments as data in layers (global < product < family) through `aoex uasm exits attach`; no GUI form |
| UX9 | Code-level extension: SDK, plug-ins, providers, custom node or job types | **partial** — the store is a library crate (`uasm-lib-stor`) other families write through; no provider of its own |

### 3.3 Run constraints — group RC

| # | Capability | AO |
|---|---|---|
| RC1 | Per-step time limit | **full** — the `ingest` (30m), `merge` (30m) and `migrate` (1h) cards declare `constraints: time`, bound to `TIMEOUT`; wlen ends the step |
| RC2 | Per-step resource limits (CPU, memory, GPU, placement) | **full** — `cores`, `memory`, `io-weight` bound to the step's cgroup by wlen; `gpus` and `partition` through the cluster scheduler (enterprise) |
| RC3 | One declaration for time and resources | **full** — one `constraints:` block, values from the card, a parameter policy or a run parameter |
| RC4 | One enforcer for workflow steps and commands run on their own | **full** — a workflow step and a shell call of `aoex uasm` are both placed on wlen and recorded as a run |
| RC5 | The limits visible with the work | **full** — every graph view of ao-fgui shows the step's limits; the Runs window the use against the limit |
| RC6 | The end reason per step | **full** — `ended_by` per step: exit, timed-out, memory-limit, refused-overloaded, cancelled |

### 3.4 Event correlation — group EC

| # | Capability | AO |
|---|---|---|
| EC1 | Deduplication: repeated events of the same source/key become one event, with a count/first/last seen | **partial** — failed card runs only: wfen keys `wfen.run.failed` by msgh's correlator; no card of uasm declares an event result |
| EC2 | Rule-based grouping across sources and assets (match, key, time window) | **partial** — the family's rules apply to its failed-run notices only |
| EC3 | Topology-aware root/symptom: a dependent's events grouped under the root cause (dependency graph) | **missing** — the register's relationships are not handed to the correlator |
| EC4 | Standing correlation: continuous over the live stream (not only a one-shot command) | **partial** — standing only for failed card runs |
| EC5 | Downstream noise reduction: one notification / ticket per correlated event, not per member | **partial** — a failed run's notice is sent once per correlated event; run failures only |
| EC6 | Correlated events visible with their members: CLI and GUI view, drill-down to members | **missing** — no card of uasm declares an event result, so `results list` and the Results window show none |

### 3.5 Learning and fulfilment — group LF

*Values, not grades; not counted. The typical activity **RG1** — bring discovery output into the register and find the assets with gaps.*

| # | Row | AO |
|---|---|---|
| LF1 | Concepts before RG1 | 3 — an asset with facets, a class that expects facets, the one register |
| LF2 | GUI steps | the `ingest` card in the Commands window (2 panels · 1 required field, `FILES`); the gaps in the Assets window |
| LF3 | CLI steps | 2 — `aoex uasm ingest --files …`, `aoex uasm list --gaps true` |
| LF6 | Same activity on every surface (CLI, GUI, workflow step, REST) | 4 of 4 — one card per verb, the Assets window (read), the shared REST API (`aoex uasm serve`) |
| LF7 | Side artefacts | the store on first use (`$AO_DATA/uasm/uasm.redb`) |

### 3.6 Counts

AO cells by grade (§1, §2, §3.1–§3.4; the LF rows are values):

| Group | rows | full | partial | missing |
|---|---|---|---|---|
| §1 register rows | 5 | 3 | 2 | 0 |
| §2 own capabilities | 7 | 2 | 1 | 4 |
| N | 26 | 0 | 17 | 9 |
| UX | 9 | 2 | 5 | 2 |
| RC | 6 | 6 | 0 | 0 |
| EC | 6 | 0 | 4 | 2 |
| total | 59 | 13 | 29 | 17 |

## 4. Gaps — where uasm is behind

| # | Gap (rows) | Priority | Closing item |
|---|---|---|---|
| 1 | Relationships not in the GUI (R1) | high | a Relations block in the Assets window (ao-fgui) |
| 2 | No identification rules, no source precedence, no unmerge (I5) | high | `merge --by serial\|code\|fqdn\|mac`, a precedence table, `unmerge` (not ruled) |
| 3 | No class set, no site class catalogue (R2) | medium | `aoex uasm class set`, `$AO_HOME/config/uasm/classes.yaml` |
| 4 | No lifecycle state in the register (R3) | medium | depends on where the lifecycle lives (uasm or iasf; not ruled) |
| 5 | No bulk import or export (R4) | medium | `aoex uasm import --file x.csv --map …`, `aoex uasm export --format csv\|json` |
| 6 | No events of its own to the notifier, no declared results (N1–N26, EC1, EC6) | medium | `results:` on the ingest, merge and migrate cards; register events to `aoex ntfr send` |
| 7 | Read-only GUI (R7) | medium | facet set, merge and migrate forms in the Assets window (ao-fgui) |
| 8 | No discovery feed shipped (I4) | medium | a discovery → register schedule (not ruled) |
| 9 | No script exits (UX6, UX7) | low | user exits WP6 (`ao-ao/docs/md/user-exits.md`) |
