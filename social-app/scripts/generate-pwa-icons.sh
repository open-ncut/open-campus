#!/usr/bin/env bash
# Regenerate the PWA icons committed under public/icons.
#
# Run this after the native app icon changes. The generated PNGs are committed
# so the production build does not need ImageMagick.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
src="${PWA_ICON_SOURCE:-$root/assets/app-icons/ios_icon_default_next.png}"
out="$root/public/icons"

if ! command -v magick >/dev/null 2>&1; then
  echo "error: ImageMagick (magick) is required to regenerate PWA icons" >&2
  exit 1
fi

if [[ ! -f "$src" ]]; then
  echo "error: icon source not found: $src" >&2
  exit 1
fi

mkdir -p "$out"

# Flatten transparency onto the brand background. iOS adds a black background
# to transparent apple-touch-icons, so these must be opaque.
for size in 192 512; do
  magick "$src" \
    -resize "${size}x${size}" \
    -background '#006AFF' -alpha remove -alpha off \
    -strip -depth 8 \
    "$out/icon-${size}.png"
done

magick "$src" \
  -resize 180x180 \
  -background '#006AFF' -alpha remove -alpha off \
  -strip -depth 8 \
  "$out/apple-touch-icon-180.png"

# Keep the butterfly inside Android's maskable safe zone so adaptive icon
# masks do not clip it.
magick -size 512x512 xc:'#006AFF' \
  \( "$src" -resize 410x410 -background '#006AFF' -alpha remove -alpha off \) \
  -gravity center -composite \
  -strip -depth 8 \
  "$out/icon-maskable-512.png"

magick identify "$out"/*.png
