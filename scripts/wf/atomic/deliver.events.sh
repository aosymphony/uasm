#!/usr/bin/env bash
# deliver events.sh — standalone shell form of ../../../specs/run/wf/atomic/deliver.events.yaml.
# Deliver the register events the outbox holds to their subscriptions;
# a delivered event leaves the outbox, a failed one stays and is
# counted. A changing command delivers by itself after its commit;
# this is the retry
# 1 step(s).
# Optional (--flag, or environment variable): --workflow, --workload,
# --dry-run, --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
DRY_RUN="${DRY_RUN:-false}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --dry-run) DRY_RUN="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: events"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum deliver events --dry-run "${DRY_RUN}" --store "${STORE}" --output "${OUTPUT}"

log "deliver events complete."
