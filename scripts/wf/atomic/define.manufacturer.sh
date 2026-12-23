#!/usr/bin/env bash
# define manufacturer.sh — standalone shell form of ../../../specs/run/wf/atomic/define.manufacturer.yaml.
# Define a manufacturer of the model catalogue and the names it goes
# by (`--aliases HPE,hp`); a name compares without case, blanks or
# punctuation. An alias another manufacturer goes by is refused
# 1 step(s).
# Required (export as environment variables): NAME
# Optional (--flag, or environment variable): --workflow, --workload,
# --aliases, --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${NAME:?required — set the NAME environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
ALIASES="${ALIASES:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --aliases) ALIASES="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: manufacturer"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum define manufacturer --name "${NAME}" --aliases "${ALIASES}" --store "${STORE}" --output "${OUTPUT}"

log "define manufacturer complete."
