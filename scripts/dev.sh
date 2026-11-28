#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

echo "Starting Open Campus Rust XRPC backend on http://localhost:3000 ..."
(
  cd "$ROOT_DIR/server"
  cargo run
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

if [ ! -x "./node_modules/.bin/expo" ]; then
  echo "Error: social-app/node_modules is missing. Run pnpm install in social-app first." >&2
  exit 1
fi

export BROWSER="${BROWSER:-none}"
./node_modules/.bin/expo start --web
