#!/usr/bin/env bash
# ingest.sh — standalone shell form of ../../../specs/run/wf/base/ingest.yaml.
# Ingest discovery output into the asset register
# 1 step(s).
# Required (export as environment variables): FILES
# Optional (--flag, or environment variable): --workflow, --workload,
# --family, --store, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${FILES:?required — set the FILES environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
FAMILY="${FAMILY:-disc}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --family) FAMILY="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: ingest"
aoex uasm ingest --family "${FAMILY}" --store "${STORE}" --output "${OUTPUT}" --files ${FILES}

log "ingest complete."
