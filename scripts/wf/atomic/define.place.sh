#!/usr/bin/env bash
# define place.sh — standalone shell form of ../../../specs/run/wf/atomic/define.place.yaml.
# Define a place: a site, a building, a floor, a room or a zone, and
# the place it lies in. An asset is there when its `physical.place` is
# the place's code or one of its aliases — what plnt, asim or aspm
# call it. Defining it again replaces it
# 1 step(s).
# Required (export as environment variables): PLACE, PLACE_KIND
# Optional (--flag, or environment variable): --workflow, --workload,
# --name, --parent, --coordinates, --aliases, --store, --output,
# --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${PLACE:?required — set the PLACE environment variable}"
: "${PLACE_KIND:?required — set the PLACE_KIND environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
NAME="${NAME:-}"
PARENT="${PARENT:-}"
COORDINATES="${COORDINATES:-}"
ALIASES="${ALIASES:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --name) NAME="$2"; shift 2 ;;
    --parent) PARENT="$2"; shift 2 ;;
    --coordinates) COORDINATES="$2"; shift 2 ;;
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

log "Step 1/1: place"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum define place --place "${PLACE}" --place-kind "${PLACE_KIND}" --name "${NAME}" --parent "${PARENT}" --coordinates "${COORDINATES}" --aliases "${ALIASES}" --store "${STORE}" --output "${OUTPUT}"

log "define place complete."
