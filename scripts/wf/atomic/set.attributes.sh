#!/usr/bin/env bash
# set attributes.sh — standalone shell form of ../../../specs/run/wf/atomic/set.attributes.yaml.
# Set attribute values of an asset, each checked against its class: an
# attribute the class does not name, or a value not of its type, is
# refused. Every write is an event
# 1 step(s).
# Required (export as environment variables): ID, SET
# Optional (--flag, or environment variable): --workflow, --workload,
# --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${ID:?required — set the ID environment variable}"
: "${SET:?required — set the SET environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: attributes"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum set attributes --id "${ID}" --set "${SET}" --store "${STORE}" --output "${OUTPUT}"

log "set attributes complete."
