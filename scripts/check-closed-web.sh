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

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/social-app"
nginx_conf="$root/deploy/closed/nginx.conf"

if [[ ! -d "$app/src" ]]; then
  echo "error: missing social-app/src directory" >&2
  exit 1
fi

if [[ "$check_dist" -eq 1 ]]; then
  closed_helper="$app/src/env/openCampusClosed.js"
  if [[ -f "$closed_helper" ]]; then
    node -e '
      const { pathToFileURL } = require("node:url");
      import(pathToFileURL(process.argv[1]).href)
        .then(mod => {
          const fn = mod.resolveOpenCampusClosed || mod.default?.resolveOpenCampusClosed;
          if (typeof fn !== "function") {
            throw new Error("resolveOpenCampusClosed export missing in " + process.argv[1]);
          }
          const closed = fn({
            envValue: process.env.EXPO_PUBLIC_OPEN_CAMPUS_CLOSED,
            isReleaseBuild: true,
            strict: true,
          });
          if (!closed) {
            throw new Error("EXPO_PUBLIC_OPEN_CAMPUS_CLOSED evaluated to false");
          }
        })
        .catch(err => {
          console.error(
            "error: refusing to validate a production web build with EXPO_PUBLIC_OPEN_CAMPUS_CLOSED disabled (" +
              (err?.message || String(err)) +
              ")"
          );
          process.exit(1);
        });
    ' "$closed_helper"
  else
    closed_lc="$(printf '%s' "${EXPO_PUBLIC_OPEN_CAMPUS_CLOSED:-true}" | tr '[:upper:]' '[:lower:]')"
    if [[ "$closed_lc" == "false" || "$closed_lc" == "0" || "$closed_lc" == "off" || "$closed_lc" == "no" ]]; then
      echo "error: refusing to validate a production web build with EXPO_PUBLIC_OPEN_CAMPUS_CLOSED disabled" >&2
      exit 1
    fi
  fi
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

check_csp_parity() {
  local html_file="$1" label="$2" strip_dev_loopback="${3:-0}"
  if [[ ! -f "$nginx_conf" ]]; then
    echo "error: missing edge nginx config ($nginx_conf)" >&2
    exit 1
  fi

  node - "$nginx_conf" "$html_file" "$label" "$strip_dev_loopback" <<'EOF'
const fs = require('node:fs')

const [nginxPath, htmlPath, label, stripDev] = process.argv.slice(2)
const nginxSrc = fs.readFileSync(nginxPath, 'utf8')
const htmlSrc = fs.readFileSync(htmlPath, 'utf8')

const nginxMatch = nginxSrc.match(
  /\badd_header\s+Content-Security-Policy\s+"([^"]+)"/,
)
if (!nginxMatch) {
  console.error(`error: could not extract Content-Security-Policy header from ${nginxPath}`)
  process.exit(1)
}

const htmlMatch = htmlSrc.match(
  /<meta\s+http-equiv="Content-Security-Policy"[\s\S]*?content="([^"]+)"/i,
)
if (!htmlMatch) {
  console.error(`error: could not extract Content-Security-Policy meta tag from ${label}`)
  process.exit(1)
}

function parseCsp(raw, sourceName) {
  const directives = new Map()
  for (const part of raw.split(';')) {
    const trimmed = part.trim()
    if (!trimmed) continue
    const tokens = trimmed.split(/\s+/)
    const name = tokens[0].toLowerCase()
    if (directives.has(name)) {
      console.error(`error: duplicate CSP directive "${name}" in ${sourceName}`)
      process.exit(1)
    }
    directives.set(name, tokens.slice(1))
  }
  return directives
}

const nginxCsp = parseCsp(nginxMatch[1], 'deploy/closed/nginx.conf')
const frameAncestors = nginxCsp.get('frame-ancestors')
if (!frameAncestors || frameAncestors.join(' ') !== "'none'") {
  console.error("error: deploy/closed/nginx.conf CSP must include frame-ancestors 'none'")
  process.exit(1)
}
// frame-ancestors is only honored in HTTP headers, never in <meta http-equiv>.
nginxCsp.delete('frame-ancestors')

let htmlRaw = htmlMatch[1]
if (stripDev === '1') {
  htmlRaw = htmlRaw.replace(/\s+(?:https?|wss?):\/\/(?:localhost|127\.0\.0\.1):\*/g, '')
}
const htmlCsp = parseCsp(htmlRaw, label)

const problems = []
for (const [dir, nginxTokens] of nginxCsp.entries()) {
  const htmlTokens = htmlCsp.get(dir)
  if (!htmlTokens) {
    problems.push(`missing directive "${dir}" in ${label} (nginx has: ${dir} ${nginxTokens.join(' ')})`)
    continue
  }
  const a = [...nginxTokens].sort().join(' ')
  const b = [...htmlTokens].sort().join(' ')
  if (a !== b) {
    problems.push(
      `directive "${dir}" mismatch:\n` +
        `  deploy/closed/nginx.conf: ${dir} ${nginxTokens.join(' ')}\n` +
        `  ${label}: ${dir} ${htmlTokens.join(' ')}`,
    )
  }
}
for (const [dir, htmlTokens] of htmlCsp.entries()) {
  if (!nginxCsp.has(dir)) {
    problems.push(`extra directive "${dir}" in ${label} not present in deploy/closed/nginx.conf (${dir} ${htmlTokens.join(' ')})`)
  }
}

if (problems.length > 0) {
  console.error(`error: CSP drift detected between deploy/closed/nginx.conf and ${label}:`)
  for (const p of problems) {
    console.error(`  - ${p}`)
  }
  process.exit(1)
}
EOF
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
check_csp_parity "$app/public/index.html" "public/index.html (minus dev loopback)" 1
check_pwa_manifest "$app/public" "public"
check_pwa_html "$app/public/index.html" "public/index.html"

if [[ "$check_dist" -eq 1 ]]; then
  dist_dir="$app/dist"
  dist_html="$dist_dir/index.html"
  check_html_csp "$dist_html" "dist/index.html"
  check_csp_parity "$dist_html" "dist/index.html" 0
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
