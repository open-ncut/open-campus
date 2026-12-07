#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
tag="${1:-local}"
source_url="${GITHUB_SERVER_URL:-https://github.com}/${GITHUB_REPOSITORY:-open-ncut/open-campus}"
revision="$(git rev-parse HEAD)"

for image in server edge push-relay; do
  args=()
  if [[ "$image" == server ]]; then
    args+=(--build-arg "ORG_READ_TOKEN=${ORG_READ_TOKEN:-}")
  fi
  if [[ "$image" == edge ]]; then
    args+=(
      --build-arg "OPEN_CAMPUS_PUBLIC_URL=${OPEN_CAMPUS_PUBLIC_URL:-http://localhost:8080}"
      --build-arg "OPEN_CAMPUS_DOMAIN=${OPEN_CAMPUS_DOMAIN:-campus.local}"
      --build-arg "EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL=${EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL:-}"
    )
  fi
  podman build --layers --skip-unused-stages --target "$image" \
    --ulimit nofile=65536:65536 \
    --label "org.opencontainers.image.source=$source_url" \
    --label "org.opencontainers.image.revision=$revision" \
    --tag "localhost/open-campus-$image:$tag" "${args[@]}" .
done
