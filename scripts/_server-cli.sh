#!/usr/bin/env bash
# Shared CLI dispatcher for `open-campus-server` subcommands (invites / admin / trusted-verifier).
# Automatically targets a running Podman container (`open-campus-api` or `$OPEN_CAMPUS_CONTAINER`),
# or falls back to the local workspace SQLite database (`server/data/open-campus.db`).
set -euo pipefail

if [ $# -lt 1 ]; then
  echo "Usage: $0 <subcommand> [args...]" >&2
  exit 2
fi

SUBCMD="$1"
shift

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEFAULT_CONTAINER="open-campus-api"
EXPLICIT_CONTAINER="${OPEN_CAMPUS_CONTAINER:-}"
CONTAINER="${EXPLICIT_CONTAINER:-$DEFAULT_CONTAINER}"

run_in_container() {
  local name="$1"
  shift

  if [ "$(podman inspect -f '{{.State.Running}}' "$name" 2>/dev/null || true)" != "true" ]; then
    echo "Error: container '$name' exists but is not running. Start it first and retry." >&2
    exit 1
  fi

  exec podman exec "$name" open-campus-server "$SUBCMD" "$@"
}

if [ -n "$EXPLICIT_CONTAINER" ]; then
  if ! command -v podman >/dev/null 2>&1; then
    echo "Error: OPEN_CAMPUS_CONTAINER='$EXPLICIT_CONTAINER' is set, but 'podman' is not installed." >&2
    exit 1
  fi
  if ! podman container exists "$EXPLICIT_CONTAINER"; then
    echo "Error: Podman container '$EXPLICIT_CONTAINER' does not exist." >&2
    exit 1
  fi
  run_in_container "$EXPLICIT_CONTAINER" "$@"
fi

if command -v podman >/dev/null 2>&1 && podman container exists "$CONTAINER"; then
  run_in_container "$CONTAINER" "$@"
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "Error: container '$CONTAINER' not found and 'cargo' is not available for local execution." >&2
  exit 1
fi

if [ -z "${OPEN_CAMPUS_DB_PATH:-}" ] && [ -z "${OPEN_CAMPUS_DATA_DIR:-}" ]; then
  if [ -d "$PWD/data" ]; then
    :
  else
    mkdir -p "$ROOT_DIR/server/data"
    export OPEN_CAMPUS_DATA_DIR="$ROOT_DIR/server/data"
  fi
fi

exec cargo run --quiet --manifest-path "$ROOT_DIR/Cargo.toml" --bin open-campus-server -- "$SUBCMD" "$@"
