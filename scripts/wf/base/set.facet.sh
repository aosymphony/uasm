#!/usr/bin/env bash
# set facet.sh — standalone shell form of ../../../specs/run/wf/base/set.facet.yaml.
# Write what an asset is made of — one facet at a time
# 1 step(s).
# Optional (--flag, or environment variable): --workflow, --workload,
# --id, --facet, --set, --json, --family, --confidence, --store,
# --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
ID="${ID:-}"
FACET="${FACET:-}"
SET="${SET:-}"
JSON="${JSON:-}"
FAMILY="${FAMILY:-uasm}"
CONFIDENCE="${CONFIDENCE:-1.0}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --id) ID="$2"; shift 2 ;;
    --facet) FACET="$2"; shift 2 ;;
    --set) SET="$2"; shift 2 ;;
    --json) JSON="$2"; shift 2 ;;
    --family) FAMILY="$2"; shift 2 ;;
    --confidence) CONFIDENCE="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: facet"
aoex uasm set facet --id "${ID}" --facet "${FACET}" --set "${SET}" --json "${JSON}" --family "${FAMILY}" --confidence "${CONFIDENCE}" --store "${STORE}" --output "${OUTPUT}"

log "set facet complete."
