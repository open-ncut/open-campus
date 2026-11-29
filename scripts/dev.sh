#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [ ! -x "$ROOT_DIR/social-app/node_modules/.bin/expo" ]; then
  echo "Error: social-app/node_modules is missing. Run 'just setup' first." >&2
  exit 1
fi

echo "Building Open Campus Rust XRPC backend..."
cargo build --manifest-path "$ROOT_DIR/server/Cargo.toml"

echo "Starting Open Campus Rust XRPC backend on http://localhost:3000 ..."
(
  cd "$ROOT_DIR/server"
  exec ./target/debug/open-campus-server
) &
SERVER_PID=$!

cleanup() {
  echo "Stopping Open Campus backend (PID $SERVER_PID)..."
  kill "$SERVER_PID" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

echo "Starting Open Campus Web client (social-app)..."
cd "$ROOT_DIR/social-app"
if [ -d "$ROOT_DIR/social-app/node_modules/node/bin" ]; then
  export PATH="$ROOT_DIR/social-app/node_modules/node/bin:$PATH"
fi
echo "Using Node $(node -v)"
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE:-http://localhost:3000}"
export EXPO_PUBLIC_OPEN_CAMPUS_DID="${EXPO_PUBLIC_OPEN_CAMPUS_DID:-did:web:campus.local}"
export EXPO_PUBLIC_BLUESKY_PROXY_DID="${EXPO_PUBLIC_BLUESKY_PROXY_DID:-did:web:campus.local}"
export EXPO_PUBLIC_PLC_DIRECTORY_URL="${EXPO_PUBLIC_PLC_DIRECTORY_URL:-${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE}/plc}"

export BROWSER="${BROWSER:-none}"
./node_modules/.bin/expo start --web
