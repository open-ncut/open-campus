#!/usr/bin/env bash
# Fail when production web/UI code still links to Bluesky-owned hosts or shows
# Bluesky branding in the static shell.
#
# Files that already branch on OPEN_CAMPUS_CLOSED are allowed to keep their
# public-mode fallback. The allowlist below is for leaf utilities that must
# recognize Bluesky URLs, plus non-UI fixtures; keep it narrow.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/social-app"

if [[ ! -d "$app/src" ]]; then
  echo "error: social-app submodule is not initialized" >&2
  exit 1
fi

url_re='https?://[A-Za-z0-9._%+-]*bsky\.(app|social|chat|team|network)[^"'"'"' )]*'
exclude_re='(^|/)(__tests__|__fixtures__|fixtures|Storybook|storybook|DebugMod)(/|\.)|\.test\.|\.spec\.|\.stories\.|src/locale/'
allow_re='^src/(lib/demo\.ts|lib/strings/(url-helpers|embed-player)\.ts|state/session/session-data\.ts|features/trendingWidget/|screens/Settings/components/ExportCarDialog\.tsx|lexicons/)'

hits="$(
  grep -RInE "$url_re" "$app/src" "$app/public" \
    --include='*.ts' --include='*.tsx' --include='*.js' --include='*.html' 2>/dev/null \
    | grep -vE "$exclude_re" \
    || true
)"

leaks=''
while IFS=: read -r file line content; do
  [[ -z "${file:-}" ]] && continue
  rel="${file#"$app/"}"
  # A closed-mode branch is the expected way to keep a public fallback.
  if grep -q 'OPEN_CAMPUS_CLOSED' "$file" 2>/dev/null; then
    continue
  fi
  if grep -qE "$allow_re" <<<"$rel"; then
    continue
  fi
  leaks+="${rel}:${line}:${content}"$'\n'
done <<<"$hits"

brand_hits="$(
  grep -RInE '(^|[^A-Za-z])Bluesky([^A-Za-z]|$)' \
    "$app/public/index.html" 2>/dev/null \
    || true
)"

logotype_allow_re='^src/(view/icons/Logotype\.tsx|Splash\.tsx|components/StarterPack/QrCode\.tsx)$'
logotype_hits="$(
  grep -RInE '<Logotype\b|Bluesky - Home' "$app/src" \
    --include='*.tsx' 2>/dev/null \
    | grep -vE "$exclude_re" \
    || true
)"
logotype_leaks=''
while IFS=: read -r file line content; do
  [[ -z "${file:-}" ]] && continue
  rel="${file#"$app/"}"
  if grep -q 'OPEN_CAMPUS_CLOSED' "$file" 2>/dev/null; then
    continue
  fi
  if grep -qE "$logotype_allow_re" <<<"$rel"; then
    continue
  fi
  logotype_leaks+="${rel}:${line}:${content}"$'\n'
done <<<"$logotype_hits"

native_brand_error="$(
  EXPO_PUBLIC_ENV=production \
    EXPO_PUBLIC_OPEN_CAMPUS_CLOSED=true \
    EXPO_PUBLIC_OPEN_CAMPUS_SERVICE=https://campus.example \
    node - "$app" <<'EOF' 2>&1
const path = require('node:path')
const app = process.argv[2]
const expo = require(path.join(app, 'app.config.js'))({}).expo
const problems = []
if (expo.name === 'Bluesky') problems.push('expo.name is still Bluesky')
if ((expo.ios?.associatedDomains ?? []).some(value => value.includes('bsky.'))) {
  problems.push('iOS associatedDomains still claim bsky.app/bsky.social')
}
if (
  (expo.android?.intentFilters ?? []).some(filter =>
    (filter.data ?? []).some(data => data.host === 'bsky.app'),
  )
) {
  problems.push('Android intent filters still claim bsky.app')
}
if ((expo.updates?.url ?? '').includes('bsky.app')) {
  problems.push('expo.updates.url still points at updates.bsky.app')
}
if (problems.length) {
  console.error(problems.join('\n'))
  process.exit(1)
}
EOF
)" || {
  echo "error: native app config still carries Bluesky branding/links:" >&2
  echo "$native_brand_error" >&2
  exit 1
}

if [[ -n "$leaks" || -n "$brand_hits" || -n "$logotype_leaks" ]]; then
  if [[ -n "$leaks" ]]; then
    echo "error: production UI still links to Bluesky-owned hosts:" >&2
    echo "$leaks" >&2
    echo >&2
  fi
  if [[ -n "$brand_hits" ]]; then
    echo "error: public/index.html still contains Bluesky branding:" >&2
    echo "$brand_hits" >&2
    echo >&2
  fi
  if [[ -n "$logotype_leaks" ]]; then
    echo "error: UI files render <Logotype> or Bluesky - Home without OPEN_CAMPUS_CLOSED guard:" >&2
    echo "$logotype_leaks" >&2
    echo >&2
  fi
  echo "Replace these with Open Campus routes or configured service URLs." >&2
  echo "If a leaf utility must recognize Bluesky URLs, add a narrow allowlist" >&2
  echo "entry in scripts/check-brand-links.sh." >&2
  exit 1
fi

echo "brand-link check passed"
