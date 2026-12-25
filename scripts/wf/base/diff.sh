#!/usr/bin/env bash
# diff.sh — standalone shell form of ../../../specs/run/wf/base/diff.yaml.
# What changed in the asset register between two days
# 1 step(s).
# Required (export as environment variables): FROM
# Optional (--flag, or environment variable): --workflow, --workload,
# --to, --store, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${FROM:?required — set the FROM environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
TO="${TO:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --to) TO="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: diff"
aoex asum diff --from "${FROM}" --to "${TO}" --store "${STORE}" --output "${OUTPUT}"

log "diff complete."
