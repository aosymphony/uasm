#!/usr/bin/env bash
# models.sh — standalone shell form of ../../../specs/run/wf/base/models.yaml.
# The model catalogue: manufacturers with their aliases, models with
# their specifications
# 1 step(s).
# Optional (--flag, or environment variable): --workflow, --workload,
# --store, --manufacturer, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
STORE="${STORE:-}"
MANUFACTURER="${MANUFACTURER:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --manufacturer) MANUFACTURER="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: models"
aoex asum models --manufacturer "${MANUFACTURER}" --store "${STORE}" --output "${OUTPUT}"

log "models complete."
