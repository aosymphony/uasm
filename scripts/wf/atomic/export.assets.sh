#!/usr/bin/env bash
# export assets.sh — standalone shell form of ../../../specs/run/wf/atomic/export.assets.yaml.
# Export the register, or the assets of a class, with a facet or that
# filters match, as CSV (the columns the import reads) or JSON
# 1 step(s).
# Optional (--flag, or environment variable): --workflow, --workload,
# --format, --class, --facet, --where, --output-file, --store,
# --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
FORMAT="${FORMAT:-csv}"
CLASS="${CLASS:-}"
FACET="${FACET:-}"
WHERE="${WHERE:-}"
OUTPUT_FILE="${OUTPUT_FILE:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --format) FORMAT="$2"; shift 2 ;;
    --class) CLASS="$2"; shift 2 ;;
    --facet) FACET="$2"; shift 2 ;;
    --where) WHERE="$2"; shift 2 ;;
    --output-file) OUTPUT_FILE="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: assets"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum export assets --format "${FORMAT}" --class "${CLASS}" --facet "${FACET}" --where "${WHERE}" --output-file "${OUTPUT_FILE}" --store "${STORE}" --output "${OUTPUT}"

log "export assets complete."
