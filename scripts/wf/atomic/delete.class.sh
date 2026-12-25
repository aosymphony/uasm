#!/usr/bin/env bash
# delete class.sh — standalone shell form of ../../../specs/run/wf/atomic/delete.class.yaml.
# Delete an estate class; refused while an asset is of it, and for a
# built-in class
# 1 step(s).
# Required (export as environment variables): CODE
# Optional (--flag, or environment variable): --workflow, --workload,
# --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${CODE:?required — set the CODE environment variable}"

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

log "Step 1/1: class"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum delete class --code "${CODE}" --store "${STORE}" --output "${OUTPUT}"

log "delete class complete."
