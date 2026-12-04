#!/usr/bin/env bash
# Enforce the open-campus closed-web invariants on production frontend code
# (and optionally on exported `social-app/dist` when `--dist` is passed).
#
# Test files, fixtures, and Storybook are exempt because they intentionally
# contain external URLs to prove the guards reject them.
set -euo pipefail

check_dist=0
if [[ "${1:-}" == "--dist" ]]; then
  check_dist=1
elif [[ $# -gt 0 ]]; then
  echo "Usage: $0 [--dist]" >&2
  exit 1
fi

if [[ "$check_dist" -eq 1 ]] &&
  { [[ "${EXPO_PUBLIC_OPEN_CAMPUS_CLOSED:-true}" == "false" ]] ||
    [[ "${EXPO_PUBLIC_OPEN_CAMPUS_CLOSED:-true}" == "0" ]]; }; then
  echo "error: refusing to validate a production web build with EXPO_PUBLIC_OPEN_CAMPUS_CLOSED disabled" >&2
  exit 1
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/social-app"

if [[ ! -d "$app/src" ]]; then
  echo "error: social-app submodule is not initialized" >&2
  exit 1
fi

exclude_re='(^|/)(__tests__|__fixtures__|fixtures|Storybook|storybook)(/|\.)|\.test\.|\.spec\.|\.stories\.'
forbidden_re='cdn\.bsky\.app|cardyb\.bsky\.app|gifs\.bsky\.app|video\.bsky\.app|/proxy/image|ogcard\.cdn\.bsky\.app'

check_html_csp() {
  local html_file="$1" label="$2"
  if [[ ! -f "$html_file" ]]; then
    echo "error: missing $label ($html_file)" >&2
    exit 1
  fi

  if ! grep -q 'http-equiv="Content-Security-Policy"' "$html_file"; then
    echo "error: $label has no Content-Security-Policy meta tag" >&2
    exit 1
  fi

  if ! grep -q "frame-src 'none'" "$html_file" ||
    ! grep -q "object-src 'none'" "$html_file" ||
    ! grep -q "img-src 'self' blob: data:" "$html_file" ||
    ! grep -q "connect-src 'self' blob: data:" "$html_file" ||
    ! grep -q "script-src 'self'" "$html_file"; then
    echo "error: $label CSP is missing required closed-mode directives" >&2
    echo "error: connect-src must include blob: and data: for local image upload compression" >&2
    exit 1
  fi

  if grep -qE "connect-src[^;]*[[:space:]]\*([[:space:];]|$)|img-src[^;]*[[:space:]]\*([[:space:];]|$)" "$html_file"; then
    echo "error: $label CSP must not use wildcard connect-src or img-src" >&2
    exit 1
  fi

  if [[ "$label" == "dist/index.html" ]] &&
    grep -qE "(https?|wss?)://(localhost|127\.0\.0\.1):\*" "$html_file"; then
    echo "error: $label still allows loopback origins; post-web-build.js must strip development CSP entries" >&2
    exit 1
  fi

  if grep -qE "<script(>|[[:space:]]*>)" "$html_file"; then
    echo "error: $label contains inline scripts; use a same-origin file" >&2
    exit 1
  fi
}

check_pwa_manifest() {
  local base="$1" label="$2"
  local manifest="$base/manifest.webmanifest"
  local icons_dir="$base/icons"

  if [[ ! -f "$manifest" ]]; then
    echo "error: missing $label PWA manifest ($manifest)" >&2
    exit 1
  fi

  if grep -qE 'https?://' "$manifest"; then
    echo "error: $label PWA manifest must not contain external URLs" >&2
    exit 1
  fi

  local field
  for field in \
    '"id"[[:space:]]*:[[:space:]]*"/"' \
    '"name"[[:space:]]*:[[:space:]]*"[^"]+"' \
    '"short_name"[[:space:]]*:[[:space:]]*"[^"]+"' \
    '"start_url"[[:space:]]*:[[:space:]]*"/"' \
    '"scope"[[:space:]]*:[[:space:]]*"/"' \
    '"display"[[:space:]]*:[[:space:]]*"standalone"' \
    '"sizes"[[:space:]]*:[[:space:]]*"192x192"' \
    '"sizes"[[:space:]]*:[[:space:]]*"512x512"' \
    '"purpose"[[:space:]]*:[[:space:]]*"maskable"'; do
    if ! grep -qE "$field" "$manifest"; then
      echo "error: $label PWA manifest is missing required field/icon pattern: $field" >&2
      exit 1
    fi
  done

  local icon
  for icon in \
    icon-192.png \
    icon-512.png \
    icon-maskable-512.png \
    apple-touch-icon-180.png; do
    if [[ ! -s "$icons_dir/$icon" ]]; then
      echo "error: missing $label PWA icon ($icons_dir/$icon)" >&2
      exit 1
    fi
  done
}

check_pwa_html() {
  local html_file="$1" label="$2"
  local needle
  for needle in \
    'rel="manifest" href="/manifest.webmanifest"' \
    'name="apple-mobile-web-app-capable" content="yes"' \
    'rel="apple-touch-icon"'; do
    if ! grep -qF "$needle" "$html_file"; then
      echo "error: $label is missing PWA markup: $needle" >&2
      exit 1
    fi
  done
}

hits="$(
  grep -RInE "$forbidden_re" \
    "$app/src" "$app/public" "$app/bskyweb/templates" "$app/bskyweb/static" \
    --include='*.ts' --include='*.tsx' --include='*.js' --include='*.html' 2>/dev/null \
    | grep -vE "$exclude_re" \
    || true
)"

if [[ -n "$hits" ]]; then
  echo "error: production frontend still references automatic external media:" >&2
  echo "$hits" >&2
  echo >&2
  echo "Only same-origin /blobs/<cid>, file:, blob:, data: image/video previews" >&2
  echo "may be loaded automatically. Move metadata fetching to campus-sync." >&2
  exit 1
fi

check_html_csp "$app/public/index.html" "public/index.html"
check_pwa_manifest "$app/public" "public"
check_pwa_html "$app/public/index.html" "public/index.html"

if [[ "$check_dist" -eq 1 ]]; then
  dist_dir="$app/dist"
  dist_html="$dist_dir/index.html"
  check_html_csp "$dist_html" "dist/index.html"
  check_pwa_manifest "$dist_dir" "dist"
  check_pwa_html "$dist_html" "dist/index.html"

  if grep -q '/assets/assets/fonts/inter/InterVariable\.woff2' "$dist_html"; then
    echo "error: dist/index.html still references unhashed InterVariable.woff2 (did post-web-build.js run?)" >&2
    exit 1
  fi

  while IFS= read -r font_rel; do
    [[ -n "$font_rel" ]] || continue
    if [[ ! -f "$dist_dir$font_rel" ]]; then
      echo "error: dist/index.html references missing font file $dist_dir$font_rel" >&2
      exit 1
    fi
  done < <(grep -oE '/assets/assets/fonts/inter/[^")]+' "$dist_html" | sort -u)

  echo "closed-web check passed (source + dist)"
else
  echo "closed-web check passed"
fi
