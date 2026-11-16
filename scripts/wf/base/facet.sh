#!/usr/bin/env bash
# facet.sh — standalone shell form of ../../../specs/run/wf/base/facet.yaml.
# Write what an asset is made of — one facet at a time
# 1 step(s).
# Optional (--flag, or environment variable): --subcommand,
# --workflow, --workload, --id, --facet, --set, --json, --family,
# --confidence, --store, --output
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

SUBCOMMAND="${SUBCOMMAND:-set}"
WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
ID="${ID:-}"
FACET="${FACET:-}"
SET="${SET:-}"
JSON="${JSON:-}"
FAMILY="${FAMILY:-uasm}"
CONFIDENCE="${CONFIDENCE:-1.0}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"

while [ $# -gt 0 ]; do
  case "$1" in
    --subcommand) SUBCOMMAND="$2"; shift 2 ;;
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --id) ID="$2"; shift 2 ;;
    --facet) FACET="$2"; shift 2 ;;
    --set) SET="$2"; shift 2 ;;
    --json) JSON="$2"; shift 2 ;;
    --family) FAMILY="$2"; shift 2 ;;
    --confidence) CONFIDENCE="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: facet"
echo "step facet has guarded alternatives — run this card with the workflow engine (aoex wfen run)" >&2
exit 2

log "facet complete."
