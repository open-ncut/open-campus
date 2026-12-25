#!/usr/bin/env bash
# Open Campus 前端统一运行环境（支持被 source，也可直接作为命令包装器执行）。
#
# 用法：
#   source ./scripts/web-env.sh
#   ./scripts/web-env.sh expo start --web
#   ./scripts/web-env.sh pnpm install --frozen-lockfile

OPEN_CAMPUS_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SOCIAL_APP_DIR="${SOCIAL_APP_DIR:-$OPEN_CAMPUS_ROOT/social-app}"

if [ -d "$SOCIAL_APP_DIR/node_modules/.bin" ]; then
  export PATH="$SOCIAL_APP_DIR/node_modules/.bin:$PATH"
fi
if [ -d "$SOCIAL_APP_DIR/node_modules/node/bin" ]; then
  export PATH="$SOCIAL_APP_DIR/node_modules/node/bin:$PATH"
fi

export OPEN_CAMPUS_PORT="${OPEN_CAMPUS_PORT:-3000}"
export OPEN_CAMPUS_WEB_PORT="${OPEN_CAMPUS_WEB_PORT:-8081}"
export OPEN_CAMPUS_DOMAIN="${OPEN_CAMPUS_DOMAIN:-campus.local}"

# Single script source for deriving EXPO_PUBLIC_OPEN_CAMPUS_* from
# OPEN_CAMPUS_DOMAIN / OPEN_CAMPUS_PUBLIC_URL / EXPO_PUBLIC_OPEN_CAMPUS_SERVICE.
_oc_default_service="${OPEN_CAMPUS_PUBLIC_URL:-http://localhost:${OPEN_CAMPUS_PORT}}"
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE:-${_oc_default_service%/}}"
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE%/}"
unset _oc_default_service

export EXPO_PUBLIC_OPEN_CAMPUS_CLOSED="${EXPO_PUBLIC_OPEN_CAMPUS_CLOSED:-true}"
export EXPO_PUBLIC_OPEN_CAMPUS_DID="${EXPO_PUBLIC_OPEN_CAMPUS_DID:-did:web:${OPEN_CAMPUS_DOMAIN}}"
export EXPO_PUBLIC_BLUESKY_PROXY_DID="${EXPO_PUBLIC_BLUESKY_PROXY_DID:-${EXPO_PUBLIC_OPEN_CAMPUS_DID}}"
export EXPO_PUBLIC_PLC_DIRECTORY_URL="${EXPO_PUBLIC_PLC_DIRECTORY_URL:-${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE}/plc}"
if [ -z "${EXPO_PUBLIC_RELEASE_VERSION:-}" ] && [ -f "$SOCIAL_APP_DIR/package.json" ]; then
  EXPO_PUBLIC_RELEASE_VERSION="$(sed -n 's/^[[:space:]]*"version":[[:space:]]*"\([^"]*\)".*/\1/p' "$SOCIAL_APP_DIR/package.json" | head -n 1)"
  export EXPO_PUBLIC_RELEASE_VERSION
fi

export BROWSER="${BROWSER:-none}"
# Metro 的懒加载拆包依赖 eval()，会被封闭模式 CSP 拦截，统一关闭。
export EXPO_NO_METRO_LAZY="${EXPO_NO_METRO_LAZY:-1}"
# Metro 默认把转换缓存放在 /tmp（tmpfs，重启即清空且占用内存）。固定到仓库内
# 的 .cache 目录后，just dev / build-web / release 都能复用上次的转换结果：
# 实测 Web 导出冷缓存约 55s，命中缓存约 5s。
export EXPO_METRO_CACHE_OUTPUT_DIR="${EXPO_METRO_CACHE_OUTPUT_DIR:-$OPEN_CAMPUS_ROOT/.cache/metro}"

oc_pnpm_version() {
  local version=""
  if command -v node >/dev/null 2>&1 && [ -f "$SOCIAL_APP_DIR/package.json" ]; then
    version="$(node -e 'const p = require(process.argv[1]); process.stdout.write(p.devEngines?.packageManager?.version || "")' \
      "$SOCIAL_APP_DIR/package.json" 2>/dev/null)" || version=""
  fi
  printf '%s\n' "${version:-12.16.1}"
}

oc_pnpm() {
  if command -v pnpm >/dev/null 2>&1; then
    pnpm "$@"
  else
    # Bootstrap pnpm outside the app so npm does not enforce the app's pnpm engines.
    (cd "$OPEN_CAMPUS_ROOT" && npx --prefer-offline --yes "pnpm@$(oc_pnpm_version)" --dir "$SOCIAL_APP_DIR" "$@")
  fi
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  set -euo pipefail
  if [ $# -eq 0 ]; then
    echo "Usage: $0 <command> [args...]" >&2
    exit 1
  fi
  if [ ! -f "$SOCIAL_APP_DIR/package.json" ]; then
    echo "error: 未找到 social-app/package.json" >&2
    exit 1
  fi
  cd "$SOCIAL_APP_DIR"
  if [ "$1" = "pnpm" ]; then
    shift
    oc_pnpm "$@"
  else
    exec "$@"
  fi
fi
