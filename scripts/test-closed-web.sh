#!/usr/bin/env bash
# Run Open Campus closed-mode frontend unit tests (or the full Jest suite with --all).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ "${1:-}" == "--all" ]]; then
  shift
  NODE_ENV=test exec "$root/scripts/web-env.sh" jest --forceExit --testTimeout=20000 --bail "$@"
fi

suites=(
  src/lib/media/__tests__/localAsset.test.ts
  src/components/Lightbox/__tests__/localize.test.ts
  src/components/images/__tests__/AutoSizedImage.test.tsx
  src/lib/strings/__tests__/embed-player.closed.test.ts
  src/lib/api/resolve.external.test.ts
  __tests__/lib/link-meta.test.ts
  __tests__/lib/string.test.ts
  src/features/followingV2/home/queries/postFeed.test.tsx
  src/components/images/Gallery/__tests__/Gallery.test.tsx
)

NODE_ENV=test exec "$root/scripts/web-env.sh" jest --forceExit --testTimeout=20000 --bail "${suites[@]}" "$@"
