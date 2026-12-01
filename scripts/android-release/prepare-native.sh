#!/usr/bin/env bash
set -euo pipefail

app="$(realpath "${1:?Usage: prepare-native.sh FRESH_SOCIAL_APP_COPY}")"
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
asset_cache="$(mktemp -d)"
trap 'rm -rf -- "$asset_cache"' EXIT

"$script_dir/download-assets.sh" "$asset_cache"
cd "$app"
pnpm exec node "$script_dir/prepare-assets.mjs" "$app" "$asset_cache"
pnpm icons:generate
env -u CI pnpm intl:compile-if-needed

cat > .env.android-release <<'ENV'
export EAS_BUILD_PLATFORM=android NODE_ENV=production EXPO_PUBLIC_ENV=production
export EXPO_PUBLIC_OPEN_CAMPUS_CLOSED=true EXPO_PUBLIC_OPEN_CAMPUS_PUSH=false
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE='https://open.oak.md'
export EXPO_PUBLIC_OPEN_CAMPUS_DID='did:web:open.oak.md'
export EXPO_PUBLIC_BLUESKY_PROXY_DID="$EXPO_PUBLIC_OPEN_CAMPUS_DID"
export EXPO_PUBLIC_PLC_DIRECTORY_URL="$EXPO_PUBLIC_OPEN_CAMPUS_SERVICE/plc"
export EXPO_PUBLIC_BUNDLE_IDENTIFIER='cc2056441f7279823a7d57ea6ca63efaa2eff3e3'
ENV
source ./.env.android-release

pnpm prebuild --platform android --no-install

# The Expo template signs release builds with its bundled debug key by default.
# Produce an unsigned APK for the Open Campus release signing key.
python3 - <<'PY'
from pathlib import Path

file = Path('android/app/build.gradle')
source = file.read_text()
start = source.index('        release {')
template_config = 'signingConfig signingConfigs.debug'
if template_config not in source[start:]:
    raise SystemExit('Review the release signing configuration in android/app/build.gradle')
file.write_text(source[:start] + source[start:].replace(template_config, 'signingConfig null', 1))
PY

{
  printf '# Open Campus Android\n\nPhosphor Icons 2.1.1 (MIT)\nhttps://github.com/phosphor-icons/core\n\n'
  cat "$asset_cache/phosphor/LICENSE"
  printf '\n\nOpen Doodles by Pablo Stanley (CC0 1.0)\nhttps://www.opendoodles.com/about\n\n'
  cat LICENSE NOTICE.md assets/fonts/inter/OFL.txt assets/icons/flags/LICENSE
} > android/app/src/main/assets/THIRD_PARTY_NOTICES.txt
