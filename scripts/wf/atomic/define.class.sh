#!/usr/bin/env bash
# define class.sh — standalone shell form of ../../../specs/run/wf/atomic/define.class.yaml.
# Define an estate class beside the built-in catalogue: the facets an
# asset of it is expected to have and the attributes of its own (a
# required one an asset lacks is a gap). Defining it again replaces it
# 1 step(s).
# Required (export as environment variables): CODE
# Optional (--flag, or environment variable): --workflow, --workload,
# --title, --expects, --attribute, --store, --output, --time-limit,
# --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${CODE:?required — set the CODE environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
TITLE="${TITLE:-}"
EXPECTS="${EXPECTS:-}"
ATTRIBUTE="${ATTRIBUTE:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --title) TITLE="$2"; shift 2 ;;
    --expects) EXPECTS="$2"; shift 2 ;;
    --attribute) ATTRIBUTE="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: class"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum define class --code "${CODE}" --title "${TITLE}" --expects "${EXPECTS}" --attribute "${ATTRIBUTE}" --store "${STORE}" --output "${OUTPUT}"

log "define class complete."
