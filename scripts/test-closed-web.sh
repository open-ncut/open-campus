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
  src/alf/fonts.test.ts
  src/locale/__tests__/campusTime.test.ts
  src/locale/__tests__/deviceLocales.test.ts
  src/lib/media/__tests__/blobAuth.test.ts
  src/lib/media/__tests__/localAsset.test.ts
  src/lib/media/__tests__/manip.auth.test.ts
  src/components/Lightbox/__tests__/localize.test.ts
  src/components/NewPostsPill/__tests__/NewPostsPill.test.tsx
  src/components/useTextCollapse.test.ts
  src/components/dms/util.test.ts
  src/components/images/__tests__/AuthenticatedImage.test.tsx
  src/components/images/__tests__/AutoSizedImage.test.tsx
  src/lib/strings/__tests__/embed-player.closed.test.ts
  src/lib/strings/__tests__/headings.test.ts
  src/components/ShareDialog/useShareDetails.test.tsx
  src/lib/sharing.test.ts
  src/lib/routes/linking.test.ts
  src/lib/routes/auth-gate.test.ts
  src/view/com/auth/__tests__/LoggedOut.test.tsx
  src/view/com/auth/__tests__/SplashScreen.web.test.tsx
  src/lib/__tests__/campus-xrpc.test.ts
  src/lib/translation/__tests__/api.test.ts
  src/lib/translation/__tests__/refCounts.test.tsx
  src/features/shared/__tests__/externalMirror.test.ts
  src/features/invites/__tests__/api.test.ts
  src/features/invites/__tests__/errors.test.ts
  src/features/invites/__tests__/InviteLanding.test.tsx
  src/features/invites/__tests__/InviteCodes.test.tsx
  src/features/contentFilters/__tests__/filters.test.ts
  src/features/contentFilters/__tests__/queries.test.ts
  src/features/contentFilters/__tests__/ContentFiltersSettingsScreen.test.tsx
  src/features/legacyMigration/__tests__/api.test.ts
  src/features/polls/__tests__/validation.test.ts
  src/features/polls/__tests__/PollEmbed.test.tsx
  src/features/polls/__tests__/PollComposer.test.tsx
  src/features/shareCard/__tests__/api.test.ts
  src/features/shareCard/__tests__/ShareCard.test.tsx
  src/features/shareCard/__tests__/ShareCardDialogFooter.test.tsx
  src/features/shareCard/helpers.test.ts
  src/features/shareCard/attribution.test.ts
  src/features/shareCard/config.test.ts
  src/lib/api/resolve.external.test.ts
  src/screens/Signup/state.test.tsx
  __tests__/lib/link-meta.test.ts
  __tests__/lib/string.test.ts
  __tests__/lib/strings/url-helpers.test.ts
  src/components/hooks/useWelcomeModal.test.ts
  src/components/moderation/ReportDialog/action.test.tsx
  src/components/moderation/ReportDialog/state.test.ts
  src/components/Post/Embed/VideoEmbed/VideoEmbedInner/__tests__/VideoEmbedInnerNative.test.tsx
  src/state/queries/__tests__/search-posts-params.test.ts
  src/features/followingV2/home/queries/postFeed.test.tsx
  src/components/images/Gallery/__tests__/Gallery.test.tsx
  src/state/session/__tests__/moderation-test.ts
  src/state/session/__tests__/network-test.ts
  src/state/session/__tests__/provider-logout-cache-test.tsx
  src/state/session/__tests__/revoke-session-test.ts
  src/components/Dialog/LazyDialog.test.tsx
  src/view/com/composer/photos/reactCropCss.test.ts
)

exec "$root/scripts/web-env.sh" "${jest_args[@]}" --runTestsByPath "${suites[@]}" "$@"
