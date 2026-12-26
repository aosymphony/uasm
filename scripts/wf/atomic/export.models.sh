#!/usr/bin/env bash
# export models.sh — standalone shell form of ../../../specs/run/wf/atomic/export.models.yaml.
# Export the model catalogue as device-type files in the layout of the
# NetBox library (`<Manufacturer>/<slug>.yaml`): the files `aoex asim
# dc model import` and `import models` read — one catalogue feeds the
# data-centre model library and another register
# 1 step(s).
# Required (export as environment variables): DIR
# Optional (--flag, or environment variable): --workflow, --workload,
# --manufacturer, --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${DIR:?required — set the DIR environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
MANUFACTURER="${MANUFACTURER:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --manufacturer) MANUFACTURER="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: models"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum export models --dir "${DIR}" --manufacturer "${MANUFACTURER}" --store "${STORE}" --output "${OUTPUT}"

log "export models complete."
