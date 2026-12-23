#!/usr/bin/env bash
# verify asset.sh — standalone shell form of ../../../specs/run/wf/atomic/verify.asset.yaml.
# Check that the stored asset is what its event log says — every event
# keeps the asset as it left it; a write that left no event shows as
# drift. Changes nothing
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

log "Step 1/1: asset"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum verify asset --id "${ID}" --all "${ALL}" --store "${STORE}" --output "${OUTPUT}"

log "verify asset complete."
