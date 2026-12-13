#!/usr/bin/env bash
set -euo pipefail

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

  exec podman exec "$name" open-campus-server trusted-verifier "$@"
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
  elif [ "$PWD" = "$ROOT_DIR" ] && [ -f "$ROOT_DIR/server/data/open-campus.db" ]; then
    export OPEN_CAMPUS_DB_PATH="$ROOT_DIR/server/data/open-campus.db"
  else
    echo "Error: container '$CONTAINER' not found and no local database path is configured." >&2
    echo "Set OPEN_CAMPUS_DB_PATH=/path/to/open-campus.db, run from a directory containing ./data, or set OPEN_CAMPUS_CONTAINER." >&2
    exit 1
  fi
fi

exec cargo run --quiet --manifest-path "$ROOT_DIR/Cargo.toml" --bin open-campus-server -- trusted-verifier "$@"
