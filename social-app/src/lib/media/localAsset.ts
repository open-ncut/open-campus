import {OPEN_CAMPUS_SERVICE} from '#/lib/constants'
import {IS_WEB} from '#/env'

/**
 * Canonical CIDv1 (raw codec + sha2-256, base32 lower) as produced by
 * campus-sync and accepted by the open-campus server.
 */
const CID_RE = /^bafkrei[a-z2-7]{51}[aeimquy4]$/

const SERVICE_ORIGIN = (() => {
  try {
    return new URL(OPEN_CAMPUS_SERVICE).origin
  } catch {
    return ''
  }
})()

/**
 * The page origin in web builds. Production may build with a different
 * `EXPO_PUBLIC_OPEN_CAMPUS_SERVICE` than the final origin, so same-origin
 * `/blobs/<cid>` must still be accepted. Native and SSR have no window.
 */
function windowOrigin(): string | undefined {
  if (typeof window === 'undefined') return undefined
  const origin = window.location?.origin
  return origin && origin !== 'null' ? origin : undefined
}

function isAllowedBlobOrigin(origin: string): boolean {
  if (SERVICE_ORIGIN && origin === SERVICE_ORIGIN) return true
  const pageOrigin = windowOrigin()
  return !!pageOrigin && origin === pageOrigin
}

function normalizeServiceBase() {
  return OPEN_CAMPUS_SERVICE.replace(/\/+$/, '')
}

function localBlobUrl(cid: string) {
  return `${normalizeServiceBase()}/blobs/${cid}`
}

function cidFromBlobPath(pathname: string): string | undefined {
  const match = /^\/blobs\/([^/]+)$/.exec(pathname)
  if (!match) return undefined
  return CID_RE.test(match[1]) ? match[1] : undefined
}

/**
 * Strictly whitelisted external image hosts permitted as a temporary fallback
 * when upstream CDN rate-limiting prevents `campus-sync` from localizing blobs.
 */
const ALLOWED_FALLBACK_IMAGE_HOSTS = new Set(['img.xiaoyuancat.com'])

function resolveFallbackExternalImageUrl(raw: string): string | undefined {
  if (raw.includes('?') || raw.includes('#')) return undefined
  if (!raw.startsWith('https://')) return undefined
  try {
    const url = new URL(raw)
    if (url.protocol !== 'https:') return undefined
    if (url.username || url.password || url.port) return undefined
    if (!ALLOWED_FALLBACK_IMAGE_HOSTS.has(url.hostname.toLowerCase())) {
      return undefined
    }
    if (url.search || url.hash) return undefined
    const rawPath = raw.slice('https://'.length).replace(/^[^/]*/, '')
    if (!rawPath || rawPath === '/' || /\s/.test(rawPath)) return undefined
    const segments = rawPath.slice(1).split('/')
    if (segments.some(seg => !seg || seg === '.' || seg === '..')) {
      return undefined
    }
    return `https://${url.hostname.toLowerCase()}${rawPath}`
  } catch {
    return undefined
  }
}

/**
 * Returns the canonical local blob URL for a CID, `cid:<cid>`, or same-origin
 * `/blobs/<cid>` reference, or a strictly whitelisted external fallback image URL.
 */
export function resolveLocalAssetUrl(
  value: string | null | undefined,
): string | undefined {
  if (!value) return undefined
  const raw = value.trim()
  if (!raw) return undefined

  if (CID_RE.test(raw)) return localBlobUrl(raw)

  if (raw.startsWith('cid:')) {
    const cid = raw.slice('cid:'.length)
    return CID_RE.test(cid) ? localBlobUrl(cid) : undefined
  }

  if (raw.startsWith('/blobs/')) {
    const cid = cidFromBlobPath(raw)
    if (!cid) return undefined
    // On web a relative Blob URL is already same-origin with the page.
    return IS_WEB ? `/blobs/${cid}` : localBlobUrl(cid)
  }

  if (raw.startsWith('file://')) return raw
  if (raw.startsWith('blob:')) return raw
  if (raw.startsWith('data:')) {
    return /^data:(image|video)\//i.test(raw) ? raw : undefined
  }

  // Protocol-relative URLs and anything that is not an absolute URL are not
  // local assets. In particular, do not resolve paths against `window.location`
  // here: only the explicit `/blobs/<cid>` form above is trusted.
  if (raw.startsWith('//')) return undefined

  try {
    const url = new URL(raw)
    if (isAllowedBlobOrigin(url.origin) && !url.search && !url.hash) {
      const cid = cidFromBlobPath(url.pathname)
      if (cid) return `${url.origin}/blobs/${cid}`
    }
  } catch {
    // invalid URL, fall through
  }

  return resolveFallbackExternalImageUrl(raw)
}

/**
 * Whether `value` is a media URL the closed client may load automatically.
 */
export function isLocalAssetUrl(value: string | null | undefined): boolean {
  return resolveLocalAssetUrl(value) !== undefined
}
