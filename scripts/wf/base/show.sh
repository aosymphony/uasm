#!/usr/bin/env bash
# show.sh — standalone shell form of ../../../specs/run/wf/base/show.yaml.
# One asset, whole, with its facets, gaps and history
# 1 step(s).
# Optional (--flag, or environment variable): --workflow, --workload,
# --id, --code, --serial, --store, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
ID="${ID:-}"
CODE="${CODE:-}"
SERIAL="${SERIAL:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --id) ID="$2"; shift 2 ;;
    --code) CODE="$2"; shift 2 ;;
    --serial) SERIAL="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: show"
aoex uasm show --id "${ID}" --code "${CODE}" --serial "${SERIAL}" --store "${STORE}" --output "${OUTPUT}"

log "show complete."
