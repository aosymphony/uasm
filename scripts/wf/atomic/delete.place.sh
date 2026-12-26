#!/usr/bin/env bash
# delete place.sh — standalone shell form of ../../../specs/run/wf/atomic/delete.place.yaml.
# Delete a place; refused while another place lies in it or an asset
# is at it
# 1 step(s).
# Required (export as environment variables): PLACE
# Optional (--flag, or environment variable): --workflow, --workload,
# --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${PLACE:?required — set the PLACE environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: place"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum delete place --place "${PLACE}" --store "${STORE}" --output "${OUTPUT}"

log "delete place complete."
