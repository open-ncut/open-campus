#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=./web-env.sh
source "$ROOT_DIR/scripts/web-env.sh"

WORKLETS_DIR="$SOCIAL_APP_DIR/node_modules/react-native-worklets/.worklets"
mkdir -p "$WORKLETS_DIR"

EXPO_ARGS=(start --web --port "${OPEN_CAMPUS_WEB_PORT:-8081}")

# react-native-worklets 的 bundle mode 会把生成文件写进 node_modules，重装依赖
# 或清理目录后，仓库内的 Metro 转换缓存仍会引用旧文件名，启动时直接 ENOENT。
# 目录里没有生成文件时强制重建缓存。
if [ -z "$(find "$WORKLETS_DIR" -maxdepth 1 -name '*.js' -print -quit 2>/dev/null)" ]; then
  echo "react-native-worklets 缓存为空，清理 Metro 缓存后启动…"
  EXPO_ARGS+=(--clear)
fi

cd "$SOCIAL_APP_DIR"
echo "Using Node $(node -v)"
exec expo "${EXPO_ARGS[@]}" "$@"
