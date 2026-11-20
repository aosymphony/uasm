#!/usr/bin/env bash
# set facet.sh — standalone shell form of ../../../specs/run/wf/atomic/set.facet.yaml.
# Set values of one facet of an asset — added when the asset lacks it,
# merged when it has it; every write is an event and names who wrote
# it
# 1 step(s).
# Required (export as environment variables): FACET, ID
# Optional (--flag, or environment variable): --workflow, --workload,
# --confidence, --family, --json, --output, --set, --store, --time-
# limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${FACET:?required — set the FACET environment variable}"
: "${ID:?required — set the ID environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
CONFIDENCE="${CONFIDENCE:-1}"
FAMILY="${FAMILY:-uasm}"
JSON="${JSON:-}"
OUTPUT="${OUTPUT:-json}"
SET="${SET:-}"
STORE="${STORE:-}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --confidence) CONFIDENCE="$2"; shift 2 ;;
    --family) FAMILY="$2"; shift 2 ;;
    --json) JSON="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --set) SET="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: facet"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex uasm set facet --confidence "${CONFIDENCE}" --facet "${FACET}" --family "${FAMILY}" --id "${ID}" --json "${JSON}" --output "${OUTPUT}" --set "${SET}" --store "${STORE}"

log "set facet complete."
