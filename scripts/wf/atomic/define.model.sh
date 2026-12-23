#!/usr/bin/env bash
# define model.sh — standalone shell form of ../../../specs/run/wf/atomic/define.model.yaml.
# Define a model of the catalogue with its part number and its
# specifications; once the catalogue holds a model, an asset whose
# physical facet names a model it does not know has a gap
# 1 step(s).
# Required (export as environment variables): MANUFACTURER, MODEL
# Optional (--flag, or environment variable): --workflow, --workload,
# --part-number, --specs, --store, --output, --time-limit, --memory-
# limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${MANUFACTURER:?required — set the MANUFACTURER environment variable}"
: "${MODEL:?required — set the MODEL environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
PART_NUMBER="${PART_NUMBER:-}"
SPECS="${SPECS:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --part-number) PART_NUMBER="$2"; shift 2 ;;
    --specs) SPECS="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: model"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum define model --manufacturer "${MANUFACTURER}" --model "${MODEL}" --part-number "${PART_NUMBER}" --specs "${SPECS}" --store "${STORE}" --output "${OUTPUT}"

log "define model complete."
