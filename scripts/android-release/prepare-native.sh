#!/usr/bin/env bash
set -euo pipefail

app="$(realpath "${1:?Usage: prepare-native.sh FRESH_SOCIAL_APP_COPY}")"
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
if [ -n "${OPEN_CAMPUS_ASSET_CACHE:-}" ]; then
  asset_cache="$OPEN_CAMPUS_ASSET_CACHE"
  mkdir -p "$asset_cache"
else
  asset_cache="$(mktemp -d)"
  trap 'rm -rf -- "$asset_cache"' EXIT
fi

"$script_dir/download-assets.sh" "$asset_cache"
cd "$app"
pnpm exec node "$script_dir/prepare-assets.mjs" "$app" "$asset_cache"
pnpm icons:generate
env -u CI pnpm intl:compile-if-needed

export OPEN_CAMPUS_DOMAIN="${OPEN_CAMPUS_DOMAIN:-open.oak.md}"
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE:-${OPEN_CAMPUS_PUBLIC_URL:-https://${OPEN_CAMPUS_DOMAIN}}}"
export EXPO_PUBLIC_OPEN_CAMPUS_CLOSED=true
SOCIAL_APP_DIR="$app"
# shellcheck source=../web-env.sh
source "$script_dir/../web-env.sh"

{
  printf 'export EAS_BUILD_PLATFORM=android NODE_ENV=production EXPO_PUBLIC_ENV=production\n'
  printf 'export EXPO_PUBLIC_OPEN_CAMPUS_PUSH=%q\n' "${EXPO_PUBLIC_OPEN_CAMPUS_PUSH:-false}"
  printf 'export EXPO_PUBLIC_BUNDLE_IDENTIFIER=%q\n' "${EXPO_PUBLIC_BUNDLE_IDENTIFIER:-cc2056441f7279823a7d57ea6ca63efaa2eff3e3}"
  for var in \
    OPEN_CAMPUS_DOMAIN \
    EXPO_PUBLIC_OPEN_CAMPUS_CLOSED \
    EXPO_PUBLIC_OPEN_CAMPUS_SERVICE \
    EXPO_PUBLIC_OPEN_CAMPUS_DID \
    EXPO_PUBLIC_BLUESKY_PROXY_DID \
    EXPO_PUBLIC_PLC_DIRECTORY_URL; do
    printf 'export %s=%q\n' "$var" "${!var}"
  done
} > .env.android-release
source ./.env.android-release

if [ "${OPEN_CAMPUS_INCREMENTAL_PREBUILD:-0}" = "1" ] && [ -f android/app/build.gradle ]; then
  pnpm prebuild:incremental --platform android
else
  pnpm prebuild --platform android --no-install
fi

# The Expo template signs release builds with its bundled debug key by default.
# Produce an unsigned APK for the Open Campus release signing key.
python3 - <<'PY'
from pathlib import Path

file = Path('android/app/build.gradle')
source = file.read_text()
start = source.index('        release {')
template_config = 'signingConfig signingConfigs.debug'
if template_config in source[start:]:
    file.write_text(source[:start] + source[start:].replace(template_config, 'signingConfig null', 1))
elif 'signingConfig null' not in source[start:]:
    raise SystemExit('Review the release signing configuration in android/app/build.gradle')
PY

{
  printf '# Open Campus Android\n\nOpen Doodles by Pablo Stanley (CC0 1.0)\nhttps://www.opendoodles.com/about\n\n'
  cat LICENSE NOTICE.md assets/fonts/inter/OFL.txt assets/icons/flags/LICENSE
} > android/app/src/main/assets/THIRD_PARTY_NOTICES.txt
