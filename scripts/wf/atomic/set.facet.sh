#!/usr/bin/env bash
# set facet.sh — standalone shell form of ../../../specs/run/wf/atomic/set.facet.yaml.
# Set values of one facet of an asset — added when the asset lacks it,
# merged when it has it; every write is an event and names who wrote
# it
# 1 step(s).
# Required (export as environment variables): ID, FACET
# Optional (--flag, or environment variable): --workflow, --workload,
# --set, --json, --family, --confidence, --store, --output, --time-
# limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${ID:?required — set the ID environment variable}"
: "${FACET:?required — set the FACET environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
SET="${SET:-}"
JSON="${JSON:-}"
FAMILY="${FAMILY:-uasm}"
CONFIDENCE="${CONFIDENCE:-1}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --set) SET="$2"; shift 2 ;;
    --json) JSON="$2"; shift 2 ;;
    --family) FAMILY="$2"; shift 2 ;;
    --confidence) CONFIDENCE="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: facet"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex uasm set facet --id "${ID}" --facet "${FACET}" --set "${SET}" --json "${JSON}" --family "${FAMILY}" --confidence "${CONFIDENCE}" --store "${STORE}" --output "${OUTPUT}"

log "set facet complete."
