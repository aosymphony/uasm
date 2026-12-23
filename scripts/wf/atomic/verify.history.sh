#!/usr/bin/env bash
# verify history.sh — standalone shell form of ../../../specs/run/wf/atomic/verify.history.yaml.
# Check that an asset's event log is as it was written: every event is
# sealed with the hash of the one before it and of the state it left;
# a changed or missing event or state is found. Changes nothing
# 1 step(s).
# Optional (--flag, or environment variable): --workflow, --workload,
# --id, --all, --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
ID="${ID:-}"
ALL="${ALL:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --id) ID="$2"; shift 2 ;;
    --all) ALL="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: history"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum verify history --id "${ID}" --all "${ALL}" --store "${STORE}" --output "${OUTPUT}"

log "verify history complete."
