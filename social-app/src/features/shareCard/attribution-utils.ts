/**
 * Share-card attribution storage shared by the native and web adapters.
 *
 * Values are kept local to this device. A card ID is remembered for 30 days so
 * signup can attribute a conversion; daily markers are best-effort guards in
 * front of the server's own dedupe.
 */

export const SHARE_CARD_TTL_MS = 30 * 24 * 60 * 60 * 1000
export const SHARE_CARD_STORAGE_KEY = 'shareCardAttribution'
export const SHARE_CARD_MARKERS_KEY = 'shareCardDailyMarkers'

/**
 * New cards use eight unprefixed base62 characters. Legacy cards used
 * `sc_` plus an alphanumeric body, and remain valid on already-shared links.
 */
const SHARE_CARD_ID_RE = /^(?:[A-Za-z0-9]{8}|sc_[A-Za-z0-9]{1,56})$/

export type ShareAttributionStore = {
  get(key: string): string | null | undefined
  set(key: string, value: string): void
  remove(key: string): void
}

export type ShareAttribution = {
  setShareCardId(cardId: string): void
  getShareCardId(): string | undefined
  clearShareCardId(): void
  shouldTrackShareScan(cardId: string): boolean
  shouldTrackPostView(postUri: string): boolean
}

export function isValidShareCardId(value: unknown): value is string {
  return typeof value === 'string' && SHARE_CARD_ID_RE.test(value)
}

function utcDay(now: number): string {
  return new Date(now).toISOString().slice(0, 10)
}

function parseMarkers(raw: string | null | undefined, day: string) {
  if (!raw) return {}
  try {
    const parsed = JSON.parse(raw) as unknown
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return {}
    }
    const markers: Record<string, string> = {}
    for (const [key, value] of Object.entries(parsed)) {
      if (value === day) {
        markers[key] = day
      }
    }
    return markers
  } catch {
    return {}
  }
}

function claimDailyMarker(
  store: ShareAttributionStore,
  kind: 'scan' | 'view',
  id: string,
  now: number,
) {
  const day = utcDay(now)
  const markers = parseMarkers(store.get(SHARE_CARD_MARKERS_KEY), day)
  const key = `${kind}:${id}`
  if (markers[key] === day) return false
  markers[key] = day
  store.set(SHARE_CARD_MARKERS_KEY, JSON.stringify(markers))
  return true
}

export function createShareAttribution(
  store: ShareAttributionStore,
): ShareAttribution {
  return {
    setShareCardId(cardId) {
      if (!isValidShareCardId(cardId)) return
      store.set(
        SHARE_CARD_STORAGE_KEY,
        JSON.stringify({cardId, expiresAt: Date.now() + SHARE_CARD_TTL_MS}),
      )
    },

    getShareCardId() {
      const raw = store.get(SHARE_CARD_STORAGE_KEY)
      if (!raw) return undefined
      const now = Date.now()
      try {
        const parsed = JSON.parse(raw) as {
          cardId?: unknown
          expiresAt?: unknown
        }
        if (
          typeof parsed.cardId !== 'string' ||
          !isValidShareCardId(parsed.cardId) ||
          typeof parsed.expiresAt !== 'number' ||
          !Number.isFinite(parsed.expiresAt) ||
          parsed.expiresAt <= now
        ) {
          store.remove(SHARE_CARD_STORAGE_KEY)
          return undefined
        }
        return parsed.cardId
      } catch {
        store.remove(SHARE_CARD_STORAGE_KEY)
        return undefined
      }
    },

    clearShareCardId() {
      store.remove(SHARE_CARD_STORAGE_KEY)
    },

    shouldTrackShareScan(cardId) {
      if (!isValidShareCardId(cardId)) return false
      return claimDailyMarker(store, 'scan', cardId, Date.now())
    },

    shouldTrackPostView(postUri) {
      const uri = postUri.trim()
      if (!uri) return false
      return claimDailyMarker(store, 'view', uri, Date.now())
    },
  }
}
