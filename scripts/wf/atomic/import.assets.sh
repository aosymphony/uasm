#!/usr/bin/env bash
# import assets.sh — standalone shell form of ../../../specs/run/wf/atomic/import.assets.yaml.
# Import assets of any class from a CSV table: one asset per row, by
# its code, serial or FQDN; names, classes, tags, facet values and
# class attributes by column. All rows or none; `--dry-run true`
# checks every row against the register and writes nothing
# 1 step(s).
# Required (export as environment variables): FILE
# Optional (--flag, or environment variable): --workflow, --workload,
# --class, --namespace, --map, --dry-run, --store, --output, --time-
# limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${FILE:?required — set the FILE environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
CLASS="${CLASS:-}"
NAMESPACE="${NAMESPACE:-asum}"
MAP="${MAP:-}"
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
    --namespace) NAMESPACE="$2"; shift 2 ;;
    --map) MAP="$2"; shift 2 ;;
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

log "Step 1/1: assets"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum import assets --file "${FILE}" --class "${CLASS}" --namespace "${NAMESPACE}" --map "${MAP}" --dry-run "${DRY_RUN}" --store "${STORE}" --output "${OUTPUT}"

log "import assets complete."
