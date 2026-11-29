#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SERVER_PORT="${OPEN_CAMPUS_PORT:-3000}"
WEB_PORT="${OPEN_CAMPUS_WEB_PORT:-8081}"
SERVER_PID=""

if [ ! -x "$ROOT_DIR/social-app/node_modules/.bin/expo" ]; then
  echo "Error: social-app/node_modules is missing. Run 'just setup' first." >&2
  exit 1
fi

proc_cmd() {
  { tr '\0' ' ' < "/proc/$1/cmdline"; } 2>/dev/null | sed 's/[[:space:]]*$//' || true
}

# A listener left behind by an earlier `just dev` (same project) is restarted
# automatically; anything else on our ports is reported instead of silently
# starting a half-broken stack.
is_project_process() {
  local pid="$1" cwd cmd
  cwd="$(readlink "/proc/$pid/cwd" 2>/dev/null || true)"
  cmd="$(proc_cmd "$pid")"
  [ -n "$cwd" ] || return 1
  case "$cwd" in
    "$ROOT_DIR"|"$ROOT_DIR"/*) ;;
    *) return 1 ;;
  esac
  case "$cmd" in
    *open-campus-server*|*"expo start"*) return 0 ;;
    *) return 1 ;;
  esac
}

listener_pid() {
  ss -H -ltnp "sport = :$1" 2>/dev/null \
    | sed -n 's/.*pid=\([0-9][0-9]*\).*/\1/p' \
    | head -n 1
}

port_in_use() {
  [ -n "$(ss -H -ltn "sport = :$1" 2>/dev/null)" ]
}

stop_project_process() {
  local pid="$1" label="$2"
  echo "Stopping stale $label (PID $pid)..."
  kill "$pid" 2>/dev/null || true
  for _ in {1..50}; do
    kill -0 "$pid" 2>/dev/null || return 0
    sleep 0.1
  done
  kill -9 "$pid" 2>/dev/null || true
}

ensure_port_free() {
  local port="$1" label="$2" env_name="$3" pid=""
  command -v ss >/dev/null 2>&1 || return 0

  for _ in {1..3}; do
    port_in_use "$port" || return 0
    pid="$(listener_pid "$port")"
    if [ -z "$pid" ]; then
      echo "Error: port $port ($label) is in use, but its PID could not be determined." >&2
      exit 1
    fi
    if ! is_project_process "$pid"; then
      echo "Error: port $port ($label) is already in use by PID $pid: $(proc_cmd "$pid")" >&2
      echo "Stop that process, or set $env_name to another port." >&2
      exit 1
    fi
    stop_project_process "$pid" "$label"
  done

  echo "Error: port $port ($label) is still in use after stopping the old process." >&2
  exit 1
}

ensure_port_free "$SERVER_PORT" "Open Campus backend" "OPEN_CAMPUS_PORT"
ensure_port_free "$WEB_PORT" "Expo web server" "OPEN_CAMPUS_WEB_PORT"

cleanup() {
  trap - EXIT INT TERM
  if [ -n "$SERVER_PID" ] && kill -0 "$SERVER_PID" 2>/dev/null; then
    echo "Stopping Open Campus backend (PID $SERVER_PID)..."
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT INT TERM

echo "Building Open Campus Rust XRPC backend..."
cargo build --manifest-path "$ROOT_DIR/server/Cargo.toml"

echo "Starting Open Campus Rust XRPC backend on http://localhost:$SERVER_PORT ..."
(
  cd "$ROOT_DIR/server"
  exec ./target/debug/open-campus-server
) &
SERVER_PID=$!

echo "Waiting for backend to become ready..."
ready=0
for _ in {1..100}; do
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    SERVER_PID=""
    echo "Error: backend exited during startup (is OPEN_CAMPUS_PORT=$SERVER_PORT free?)." >&2
    exit 1
  fi
  if (exec 3<>"/dev/tcp/127.0.0.1/$SERVER_PORT") 2>/dev/null; then
    ready=1
    break
  fi
  sleep 0.1
done
if [ "$ready" -ne 1 ]; then
  echo "Error: backend did not open port $SERVER_PORT within 10s; see the log above." >&2
  exit 1
fi

echo "Starting Open Campus Web client (social-app) on http://localhost:$WEB_PORT ..."
cd "$ROOT_DIR/social-app"
if [ -d "$ROOT_DIR/social-app/node_modules/node/bin" ]; then
  export PATH="$ROOT_DIR/social-app/node_modules/node/bin:$PATH"
fi
echo "Using Node $(node -v)"
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE:-http://localhost:$SERVER_PORT}"
export EXPO_PUBLIC_OPEN_CAMPUS_DID="${EXPO_PUBLIC_OPEN_CAMPUS_DID:-did:web:campus.local}"
export EXPO_PUBLIC_BLUESKY_PROXY_DID="${EXPO_PUBLIC_BLUESKY_PROXY_DID:-did:web:campus.local}"
export EXPO_PUBLIC_PLC_DIRECTORY_URL="${EXPO_PUBLIC_PLC_DIRECTORY_URL:-${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE}/plc}"

export BROWSER="${BROWSER:-none}"
# Metro's lazy dev loader evaluates split bundles with eval(), which the
# closed-mode CSP forbids. Bundle them up front like the production export.
export EXPO_NO_METRO_LAZY=1
./node_modules/.bin/expo start --web --port "$WEB_PORT"
