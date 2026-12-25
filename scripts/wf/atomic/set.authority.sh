#!/usr/bin/env bash
# set authority.sh — standalone shell form of ../../../specs/run/wf/atomic/set.authority.yaml.
# Make one source the authority for a field: its value is kept over
# every other source's, in a feed and in a reconcile, and nobody is
# asked
# 1 step(s).
# Required (export as environment variables): FACET, SOURCE
# Optional (--flag, or environment variable): --workflow, --workload,
# --dry-run, --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${FACET:?required — set the FACET environment variable}"
: "${SOURCE:?required — set the SOURCE environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
DRY_RUN="${DRY_RUN:-false}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --dry-run) DRY_RUN="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: authority"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum set authority --facet "${FACET}" --source "${SOURCE}" --dry-run "${DRY_RUN}" --store "${STORE}" --output "${OUTPUT}"

log "set authority complete."
