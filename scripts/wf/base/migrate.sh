#!/usr/bin/env bash
# migrate.sh — standalone shell form of ../../../specs/run/wf/base/migrate.yaml.
# Take in the register of pasm or the store of icas
# 1 step(s).
# Required (export as environment variables): FROM, SOURCE
# Optional (--flag, or environment variable): --workflow, --workload,
# --real, --store, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${FROM:?required — set the FROM environment variable}"
: "${SOURCE:?required — set the SOURCE environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
REAL="${REAL:-false}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --real) REAL="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: migrate"
aoex uasm migrate --from "${FROM}" --source "${SOURCE}" --real "${REAL}" --store "${STORE}" --output "${OUTPUT}"

log "migrate complete."
