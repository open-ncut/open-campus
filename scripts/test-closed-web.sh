#!/usr/bin/env bash
# Run Open Campus closed-mode frontend unit tests (or the full Jest suite with --all).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

jest_args=(jest --forceExit --testTimeout=20000 --bail)
export NODE_ENV=test

if [[ "${1:-}" == "--all" ]]; then
  shift
  exec "$root/scripts/web-env.sh" "${jest_args[@]}" "$@"
fi

# A path relative to social-app selects that suite, including suites outside the core set.
if [[ -f "$root/social-app/${1:-}" ]]; then
  exec "$root/scripts/web-env.sh" "${jest_args[@]}" --runTestsByPath "$@"
fi

suites=(
  src/lib/media/__tests__/localAsset.test.ts
  src/components/Lightbox/__tests__/localize.test.ts
  src/components/images/__tests__/AutoSizedImage.test.tsx
  src/lib/strings/__tests__/embed-player.closed.test.ts
  src/lib/strings/__tests__/headings.test.ts
  src/lib/routes/linking.test.ts
  src/lib/api/resolve.external.test.ts
  __tests__/lib/link-meta.test.ts
  __tests__/lib/string.test.ts
  __tests__/lib/strings/url-helpers.test.ts
  src/components/hooks/useWelcomeModal.test.ts
  src/components/moderation/ReportDialog/action.test.tsx
  src/components/moderation/ReportDialog/state.test.ts
  src/components/Post/Embed/VideoEmbed/VideoEmbedInner/VideoEmbedInnerWeb.test.tsx
  src/state/queries/__tests__/search-posts-params.test.ts
  src/features/followingV2/home/queries/postFeed.test.tsx
  src/components/images/Gallery/__tests__/Gallery.test.tsx
  src/state/session/__tests__/moderation-test.ts
)

exec "$root/scripts/web-env.sh" "${jest_args[@]}" --runTestsByPath "${suites[@]}" "$@"
