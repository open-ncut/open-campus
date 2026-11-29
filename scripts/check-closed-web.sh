#!/usr/bin/env bash
# Enforce the open-campus closed-web invariants on production frontend code.
#
# Test files, fixtures, and Storybook are exempt because they intentionally
# contain external URLs to prove the guards reject them.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/social-app"

if [[ ! -d "$app/src" ]]; then
  echo "error: social-app submodule is not initialized" >&2
  exit 1
fi

exclude_re='(^|/)(__tests__|__fixtures__|fixtures|Storybook|storybook)(/|\.)|\.test\.|\.spec\.|\.stories\.'

forbidden_re='cdn\.bsky\.app|cardyb\.bsky\.app|gifs\.bsky\.app|video\.bsky\.app|/proxy/image|ogcard\.cdn\.bsky\.app'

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

index_html="$app/public/index.html"
if [[ ! -f "$index_html" ]]; then
  echo "error: missing public/index.html" >&2
  exit 1
fi

if ! grep -q 'http-equiv="Content-Security-Policy"' "$index_html"; then
  echo "error: public/index.html has no Content-Security-Policy meta tag" >&2
  exit 1
fi

if ! grep -q "frame-src 'none'" "$index_html" ||
  ! grep -q "object-src 'none'" "$index_html" ||
  ! grep -q "img-src 'self' blob: data:" "$index_html" ||
  ! grep -q "connect-src 'self' blob: data:" "$index_html" ||
  ! grep -q "script-src 'self'" "$index_html"; then
  echo "error: public/index.html CSP is missing required closed-mode directives" >&2
  echo "error: connect-src must include blob: and data: for local image upload compression" >&2
  exit 1
fi

if grep -qE "connect-src[^;]*[[:space:]]\*([[:space:];]|$)|img-src[^;]*[[:space:]]\*([[:space:];]|$)" "$index_html"; then
  echo "error: CSP must not use wildcard connect-src or img-src" >&2
  exit 1
fi

if grep -qE "<script(>|[[:space:]]*>)" "$index_html"; then
  echo "error: inline scripts are not allowed; use a same-origin file" >&2
  exit 1
fi

echo "closed-web check passed"
