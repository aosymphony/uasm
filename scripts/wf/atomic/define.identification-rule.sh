#!/usr/bin/env bash
# define identification-rule.sh — standalone shell form of ../../../specs/run/wf/atomic/define.identification-rule.yaml.
# Define (or replace, by name) an identification rule: two assets that
# hold the same value for every key of it are one. Of two assets, the
# first rule by priority that finds a value of every key on both sides
# decides — one when they agree, two when they differ
# 1 step(s).
# Required (export as environment variables): NAME, KEYS
# Optional (--flag, or environment variable): --workflow, --workload,
# --class, --priority, --dry-run, --store, --output, --time-limit,
# --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${NAME:?required — set the NAME environment variable}"
: "${KEYS:?required — set the KEYS environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
CLASS="${CLASS:-}"
PRIORITY="${PRIORITY:-100}"
DRY_RUN="${DRY_RUN:-false}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --class) CLASS="$2"; shift 2 ;;
    --priority) PRIORITY="$2"; shift 2 ;;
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

log "Step 1/1: identification-rule"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum define identification-rule --name "${NAME}" --keys "${KEYS}" --class "${CLASS}" --priority "${PRIORITY}" --dry-run "${DRY_RUN}" --store "${STORE}" --output "${OUTPUT}"

log "define identification-rule complete."
