#!/usr/bin/env bash
# define subscription.sh — standalone shell form of ../../../specs/run/wf/atomic/define.subscription.yaml.
# Define a subscription: the register events it wants and where they
# go — an `http(s)://` URL (a signed POST), `wfen:<command>` (an
# `aoex` command started with the event in `ASUM_EVENT`) or
# `file:<path>` (one JSON line each). Defining it again replaces it
# 1 step(s).
# Required (export as environment variables): NAME, ON, TO
# Optional (--flag, or environment variable): --workflow, --workload,
# --secret-env, --store, --output, --time-limit, --memory-limit
# Generated from the wfen workflow by ao/gen-wf-scripts.py — edit the yaml.

set -euo pipefail

: "${NAME:?required — set the NAME environment variable}"
: "${ON:?required — set the ON environment variable}"
: "${TO:?required — set the TO environment variable}"

WORKFLOW="${WORKFLOW:-wfen}"
WORKLOAD="${WORKLOAD:-wlen}"
SECRET_ENV="${SECRET_ENV:-}"
STORE="${STORE:-}"
OUTPUT="${OUTPUT:-json}"
TIME_LIMIT="${TIME_LIMIT:-}"
MEMORY_LIMIT="${MEMORY_LIMIT:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --workload) WORKLOAD="$2"; shift 2 ;;
    --secret-env) SECRET_ENV="$2"; shift 2 ;;
    --store) STORE="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --time-limit) TIME_LIMIT="$2"; shift 2 ;;
    --memory-limit) MEMORY_LIMIT="$2"; shift 2 ;;
    -h | --help) grep "^# " "$0" | sed "s/^# //"; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

log() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

log "Step 1/1: subscription"
${TIME_LIMIT:+timeout ${TIME_LIMIT}} aoex asum define subscription --name "${NAME}" --on "${ON}" --to "${TO}" --secret-env "${SECRET_ENV}" --store "${STORE}" --output "${OUTPUT}"

log "define subscription complete."
