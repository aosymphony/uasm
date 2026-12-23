#!/usr/bin/env bash
# split.sh — standalone shell form of ../../../specs/run/wf/base/split.yaml.
# Split keys off an asset into an asset of their own
# 1 step(s).
# Required (export as environment variables): ID, KEYS
# Optional (--flag, or environment variable): --workflow, --workload,
# --dry-run, --store, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${ID:?required — set the ID environment variable}"
: "${KEYS:?required — set the KEYS environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
DRY_RUN="${DRY_RUN:-true}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --dry-run) DRY_RUN="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: split"
aoex asum split --id "${ID}" --dry-run "${DRY_RUN}" --store "${STORE}" --output "${OUTPUT}" --keys ${KEYS}

log "split complete."
