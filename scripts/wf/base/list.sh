#!/usr/bin/env bash
# list.sh — standalone shell form of ../../../specs/run/wf/base/list.yaml.
# The register, by facet, by class, with gaps, or stale
# 1 step(s).
# Optional (--flag, or environment variable): --workflow, --workload,
# --facet, --class, --gaps, --stale, --where, --at, --store, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
FACET="${FACET:-}"
CLASS="${CLASS:-}"
GAPS="${GAPS:-false}"
STALE="${STALE:-0}"
WHERE="${WHERE:-}"
AT="${AT:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --facet) FACET="$2"; shift 2 ;;
    --class) CLASS="$2"; shift 2 ;;
    --gaps) GAPS="$2"; shift 2 ;;
    --stale) STALE="$2"; shift 2 ;;
    --where) WHERE="$2"; shift 2 ;;
    --at) AT="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: list"
aoex asum list --facet "${FACET}" --class "${CLASS}" --gaps "${GAPS}" --stale "${STALE}" --where "${WHERE}" --at "${AT}" --store "${STORE}" --output "${OUTPUT}"

log "list complete."
