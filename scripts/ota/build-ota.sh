#!/usr/bin/env bash
# 本地导出并签名 Open Campus Android OTA 更新包（Expo Updates v1）。
# 产物输出至 open-campus/target/ota/<runtime>/<channel>/<platform>/（含 assets/ 与 release/）。
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OPEN_CAMPUS_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd)"
SOCIAL_APP_DIR="$OPEN_CAMPUS_ROOT/social-app"

RUNTIME_VERSION="${OPEN_CAMPUS_RUNTIME_VERSION:-oc-1}"
CHANNEL="${OPEN_CAMPUS_OTA_CHANNEL:-production}"
PLATFORM="android"
DOMAIN="${OPEN_CAMPUS_DOMAIN:-open.oak.md}"
PUBLIC_URL="${OPEN_CAMPUS_PUBLIC_URL:-https://${DOMAIN}}"
PRIVATE_KEY="${OPEN_CAMPUS_OTA_PRIVATE_KEY:-$HOME/.secrets/open-campus/ota-private-key.pem}"
CERT_PATH="${OPEN_CAMPUS_OTA_CERT:-$SOCIAL_APP_DIR/code-signing/open-campus-certificate.pem}"

usage() {
  cat <<'EOF'
Usage: scripts/ota/build-ota.sh [options]

Options:
  --runtime <ver>        Target runtimeVersion (default: oc-1)
  --channel <name>       Target OTA channel (default: production)
  --platform <name>      Platform: android | ios (default: android)
  --domain <host>        Campus domain (default: open.oak.md)
  --public-url <url>     Public URL (default: https://<domain>)
  --private-key <path>   RSA private key PEM (default: ~/.secrets/open-campus/ota-private-key.pem)
  --cert <path>          Public certificate PEM for self-verification
  -h, --help             Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --runtime)
      RUNTIME_VERSION="${2:?missing value for --runtime}"
      shift 2
      ;;
    --channel)
      CHANNEL="${2:?missing value for --channel}"
      shift 2
      ;;
    --platform)
      PLATFORM="${2:?missing value for --platform}"
      shift 2
      ;;
    --domain)
      DOMAIN="${2:?missing value for --domain}"
      PUBLIC_URL="https://${DOMAIN}"
      shift 2
      ;;
    --public-url)
      PUBLIC_URL="${2:?missing value for --public-url}"
      shift 2
      ;;
    --private-key)
      PRIVATE_KEY="${2:?missing value for --private-key}"
      shift 2
      ;;
    --cert)
      CERT_PATH="${2:?missing value for --cert}"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ ! -f "$PRIVATE_KEY" ]; then
  echo "error: 未找到 OTA 签名私钥：$PRIVATE_KEY" >&2
  echo "       请先运行 scripts/ota/generate-keys.sh 或通过 --private-key / OPEN_CAMPUS_OTA_PRIVATE_KEY 指定" >&2
  exit 1
fi

export OPEN_CAMPUS_DOMAIN="$DOMAIN"
export OPEN_CAMPUS_PUBLIC_URL="$PUBLIC_URL"
export OPEN_CAMPUS_RUNTIME_VERSION="$RUNTIME_VERSION"
export OPEN_CAMPUS_OTA_CHANNEL="$CHANNEL"
export EXPO_PUBLIC_OPEN_CAMPUS_CLOSED=true
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="$PUBLIC_URL"
export EAS_BUILD_PLATFORM="$PLATFORM"
export NODE_ENV=production
export EXPO_PUBLIC_ENV=production
export EXPO_NO_TELEMETRY=1

# shellcheck source=../web-env.sh
source "$OPEN_CAMPUS_ROOT/scripts/web-env.sh"

COMMIT_SHA="$(git -C "$OPEN_CAMPUS_ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)"
APP_VERSION="$(node -p "require('$SOCIAL_APP_DIR/package.json').version")"

EXPORT_TMP="$(mktemp -d)"
trap 'rm -rf -- "$EXPORT_TMP"' EXIT

OUT_DIR="$OPEN_CAMPUS_ROOT/target/ota/${RUNTIME_VERSION}/${CHANNEL}/${PLATFORM}"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

echo "==> [1/2] Exporting $PLATFORM JS bundle & assets (runtime=$RUNTIME_VERSION channel=$CHANNEL service=$PUBLIC_URL)"
(
  cd "$SOCIAL_APP_DIR"
  pnpm lexicons:generate >/dev/null
  env -u CI pnpm intl:compile-if-needed >/dev/null
  pnpm exec expo export --platform "$PLATFORM" --output-dir "$EXPORT_TMP" --no-bytecode=false 2>/dev/null \
    || pnpm exec expo export --platform "$PLATFORM" --output-dir "$EXPORT_TMP"
)

echo "==> [2/2] Building & signing Expo Updates v1 manifest"
CERT_ARGS=()
if [ -f "$CERT_PATH" ]; then
  CERT_ARGS=(--cert "$CERT_PATH")
fi

node "$SCRIPT_DIR/build-manifest.mjs" \
  --export-dir "$EXPORT_TMP" \
  --out-dir "$OUT_DIR" \
  --public-url "$PUBLIC_URL" \
  --runtime-version "$RUNTIME_VERSION" \
  --channel "$CHANNEL" \
  --platform "$PLATFORM" \
  --private-key "$PRIVATE_KEY" \
  --commit "$COMMIT_SHA" \
  --app-version "$APP_VERSION" \
  "${CERT_ARGS[@]}"

echo "==> Signed OTA bundle ready: $OUT_DIR"
