#!/usr/bin/env bash
# Single canonical Open Campus production web export + closed-mode gate pipeline:
#   1. scripts/web-env.sh + expo export --platform web
#   2. node ./scripts/post-web-build.js
#   3. ./scripts/check-closed-web.sh --dist
#   4. ./scripts/check-brand-links.sh
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

tree_shake=1
source_maps=1
clear_cache=0

usage() {
  cat <<'EOF'
Usage: scripts/build-web.sh [--tree-shake | --fast] [--source-maps | --no-source-maps] [-c | --clear]

Options:
  --tree-shake       Enable Metro graph optimization & tree shaking (default)
  --fast             Skip experimental tree shaking for faster builds
  --source-maps      Emit source maps during web export (default)
  --no-source-maps   Omit source maps during web export
  -c, --clear        Clear Metro transform cache before exporting
  -h, --help         Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --tree-shake)
      tree_shake=1
      ;;
    --fast)
      tree_shake=0
      ;;
    --source-maps)
      source_maps=1
      ;;
    --no-source-maps)
      source_maps=0
      ;;
    -c|--clear)
      clear_cache=1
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
  shift
done

# shellcheck source=./web-env.sh
source "$ROOT_DIR/scripts/web-env.sh"

if [[ ! -f "$SOCIAL_APP_DIR/package.json" ]]; then
  echo "error: missing $SOCIAL_APP_DIR/package.json" >&2
  exit 1
fi

if [[ -d "$SOCIAL_APP_DIR/node_modules" ]]; then
  mkdir -p "$SOCIAL_APP_DIR/node_modules/react-native-worklets/.worklets"
  if [[ -f "$ROOT_DIR/scripts/ensure-locales.cjs" ]]; then
    (cd "$SOCIAL_APP_DIR" && node "$ROOT_DIR/scripts/ensure-locales.cjs")
  fi
fi

export_args=(export --platform web)
if [[ "$source_maps" -eq 1 ]]; then
  export_args+=(--source-maps)
fi
if [[ "$clear_cache" -eq 1 ]]; then
  export_args+=(-c)
fi

if [[ -x "$SOCIAL_APP_DIR/node_modules/.bin/expo" ]]; then
  expo_cmd=("$SOCIAL_APP_DIR/node_modules/.bin/expo")
else
  expo_cmd=(npx expo)
fi

(
  cd "$SOCIAL_APP_DIR"
  if [[ "$tree_shake" -eq 1 ]]; then
    EXPO_UNSTABLE_METRO_OPTIMIZE_GRAPH=1 \
    EXPO_UNSTABLE_TREE_SHAKING=1 \
      "${expo_cmd[@]}" "${export_args[@]}"
  else
    "${expo_cmd[@]}" "${export_args[@]}"
  fi
  node ./scripts/post-web-build.js
)

"$ROOT_DIR/scripts/check-closed-web.sh" --dist
"$ROOT_DIR/scripts/check-brand-links.sh"
