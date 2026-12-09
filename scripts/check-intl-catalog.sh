#!/usr/bin/env bash
# Enforce that social-app's English Lingui catalog stays in sync with source macros.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/social-app"
po="$app/src/locale/locales/en/messages.po"

if [[ ! -f "$po" ]]; then
  echo "error: missing English source catalog at $po" >&2
  exit 1
fi

tmp="$(mktemp)"
cleanup() {
  cp "$tmp" "$po"
  rm -f "$tmp"
}
trap cleanup EXIT

cp "$po" "$tmp"
"$root/scripts/web-env.sh" pnpm intl:extract >/dev/null

diff_out="$(diff -U0 "$tmp" "$po" | grep -E '^[+-]msgid ' || true)"
if [[ -n "$diff_out" ]]; then
  echo "error: English source catalog is out of date. Run 'for l in en zh-CN zh-TW zh-HK; do ./scripts/web-env.sh lingui extract --clean --locale \"\$l\"; done' and './scripts/web-env.sh pnpm intl:compile'." >&2
  printf '%s\n' "$diff_out" >&2
  exit 1
fi

echo "intl catalog check passed"
