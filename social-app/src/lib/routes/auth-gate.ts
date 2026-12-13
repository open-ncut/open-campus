import {type RouteParams} from '#/lib/routes/types'
import {router} from '#/routes'

export type RouteAccessMode = 'public-always' | 'guest-only' | 'auth-required'

/**
 * Exact route names that remain accessible both with and without a session.
 *
 * `LegacyMigrationSettings` is included per `docs/decisions-login-required-sitewide.md`
 * so external authors can look up shadow accounts, claim, or opt out without
 * registering first (and signed-in users can also link/manage bindings).
 */
export const PUBLIC_ALWAYS_ROUTES: ReadonlySet<string> = new Set([
  'Support',
  'PrivacyPolicy',
  'TermsOfService',
  'CommunityGuidelines',
  'CopyrightPolicy',
  'LegacyMigrationSettings',
])

/**
 * Exact route names accessible only when logged out (`InviteLanding`), redirecting
 * authenticated users back into the app.
 */
export const GUEST_ONLY_ROUTES: ReadonlySet<string> = new Set(['InviteLanding'])

/**
 * Exact route names that remain accessible without an active session.
 * Every other route renders the login wall (`LoggedOut`).
 */
export const PUBLIC_INFO_ROUTES: ReadonlySet<string> = new Set([
  ...PUBLIC_ALWAYS_ROUTES,
  ...GUEST_ONLY_ROUTES,
])

export function getRouteAccessMode(
  routeName: string | undefined,
): RouteAccessMode {
  if (typeof routeName === 'string') {
    if (PUBLIC_ALWAYS_ROUTES.has(routeName)) {
      return 'public-always'
    }
    if (GUEST_ONLY_ROUTES.has(routeName)) {
      return 'guest-only'
    }
  }
  return 'auth-required'
}

export function isGuestOnlyRoute(routeName: string | undefined): boolean {
  return getRouteAccessMode(routeName) === 'guest-only'
}

export function isPublicInfoRoute(routeName: string | undefined): boolean {
  return getRouteAccessMode(routeName) !== 'auth-required'
}

let pendingReturnPath: string | null = null

/**
 * Validate and normalize a pending deep-link return path.
 * Only relative in-app content paths other than the default Home root are kept.
 */
export function normalizeReturnPath(
  rawPath: string | null | undefined,
): string | null {
  if (!rawPath) {
    return null
  }
  const trimmed = rawPath.trim()
  if (!trimmed.startsWith('/') || trimmed.startsWith('//')) {
    return null
  }
  if (trimmed === '/' || trimmed === '/download') {
    return null
  }
  const [matchedRoute] = router.matchPath(trimmed)
  if (matchedRoute === 'NotFound' || isPublicInfoRoute(matchedRoute)) {
    return null
  }
  return trimmed
}

/**
 * Build a normalized in-app path (including query params, omitting nullish
 * values) from a React Navigation route name and params. Returns `null` when
 * the route is public-info, unknown, or the default Home root (`/`).
 */
export function buildBlockedRoutePath(
  routeName: string | undefined,
  params?: Record<string, unknown>,
): string | null {
  if (!routeName || isPublicInfoRoute(routeName)) {
    return null
  }
  const route = router.matchName(routeName)
  if (!route) {
    return null
  }
  const cleanParams: RouteParams = {}
  if (params) {
    for (const [key, value] of Object.entries(params)) {
      if (
        typeof value === 'string' ||
        typeof value === 'number' ||
        typeof value === 'boolean'
      ) {
        cleanParams[key] = String(value)
      }
    }
  }
  return normalizeReturnPath(route.build(cleanParams))
}

export function setPendingReturnPath(rawPath: string | null | undefined): void {
  pendingReturnPath = normalizeReturnPath(rawPath)
}

export function peekPendingReturnPath(): string | null {
  return pendingReturnPath
}

export function consumePendingReturnPath(): string | null {
  const path = pendingReturnPath
  pendingReturnPath = null
  return path
}

export function clearPendingReturnPath(): void {
  pendingReturnPath = null
}
