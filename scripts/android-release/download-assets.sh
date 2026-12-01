#!/usr/bin/env bash
set -euo pipefail

asset_cache="${1:?Usage: download-assets.sh ASSET_CACHE}"
mkdir -p "$asset_cache/phosphor" "$asset_cache/doodles"

phosphor_archive="$asset_cache/phosphor-icons-core-2.1.1.tgz"
curl --fail --silent --show-error --location --retry 3 \
  https://registry.npmjs.org/@phosphor-icons/core/-/core-2.1.1.tgz \
  --output "$phosphor_archive"
phosphor_integrity="$(openssl dgst -sha512 -binary "$phosphor_archive" | openssl base64 -A)"
if [[ "$phosphor_integrity" != 'v4ARvrip4qBCImOE5rmPUylOEK4iiED9ZyKjcvzuezqMaiRASCHKcRIuvvxL/twvLpkfnEODCOJp5dM4eZilxQ==' ]]; then
  echo 'Phosphor Icons integrity check failed' >&2
  exit 1
fi
tar -xzf "$phosphor_archive" -C "$asset_cache/phosphor" --strip-components=1

while read -r checksum name; do
  file="$asset_cache/doodles/$name.svg"
  curl --fail --silent --show-error --location --retry 3 \
    "https://opendoodles.s3-us-west-1.amazonaws.com/$name.svg" --output "$file"
  printf '%s  %s\n' "$checksum" "$file" | sha256sum --check
done <<'CHECKSUMS'
902934889ec6599d4820d3ff7d47f7a6a1d0cbe01362f60f6548c2d1b1894550  reading
ec2530045eace13aa9d9f10ffc091cab561233ec57564f04f045e6ec53bbd62a  loving
54865e02673b21f88e4ff1ad60d3eeb4e67c137ec586ee57d02bb7b0ce94ddc9  selfie
b8e031d834dc3106969d8a6dbf74e47c487bab39e97c4ff600d270c98230909e  strolling
2baafd8c17ef5046318397bb5f08f25f6e613e7e56553c5741362cca87d33586  unboxing
CHECKSUMS
