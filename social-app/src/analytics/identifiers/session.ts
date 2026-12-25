import {type AppStateStatus} from 'react-native'
import uuid from 'react-native-uuid'

import {onAppStateChange} from '#/lib/appState'
import {readRawSessionRecord} from '#/analytics/identifiers/sessionStorage'
import * as env from '#/env'
import {device} from '#/storage'

const ONE_MIN = 60 * 1e3
const TTL = 5 * ONE_MIN

/** lastEventAt starts at creation, then tracks native lifecycle or web activity. */
export type SessionRecord = {
  id: string
  lastEventAt?: number
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

/**
 * Validate the raw stored `{data: value}` envelope without a schema library.
 * Unknown fields are stripped and a missing/invalid timestamp is treated as
 * undefined instead of rejecting the whole record.
 */
export function parseStoredSessionRecord(
  value: unknown,
): SessionRecord | undefined {
  if (!isObject(value)) return undefined
  const data = value.data
  if (!isObject(data)) return undefined
  const id = data.id
  if (typeof id !== 'string' || id.length < 1) return undefined
  const record: SessionRecord = {id}
  if ('lastEventAt' in data) {
    const lastEventAt = data.lastEventAt
    record.lastEventAt =
      typeof lastEventAt === 'number' && Number.isFinite(lastEventAt)
        ? lastEventAt
        : undefined
  }
  return record
}

function isSessionIdExpired(since: number | undefined) {
  if (since === undefined) return false
  return Date.now() - since >= TTL
}

/**
 * Keep only the last raw value and its validation result. Comparing the entire
 * serialized record also detects timestamp-only changes that affect expiry.
 */
let cachedRaw: string | undefined
let cachedRecord: SessionRecord | undefined

/** Validate only when the platform-specific reader returns a changed value. */
export function readSessionRecord() {
  const raw = readRawSessionRecord()

  /**
   * Lightweight memoization to avoid re-parsing and validating if raw value
   * didn't change
   */
  if (raw === cachedRaw) return cachedRecord

  let record: SessionRecord | undefined
  if (raw) {
    try {
      record = parseStoredSessionRecord(JSON.parse(raw))
    } catch (error) {
      if (!(error instanceof SyntaxError)) throw error
    }
  }
  /*
   * Missing or invalid data must evict the previous valid result too, allowing
   * callers to create a fresh session instead of reviving a stale one.
   */
  cachedRaw = raw
  cachedRecord = record
  return record
}

function createSessionRecord(): SessionRecord {
  const record: SessionRecord = {
    id: String(uuid.v4()),
    lastEventAt: Date.now(),
  }
  device.set(['analyticsSession'], record)
  return record
}

/** Resolve identity without refreshing an existing record's activity time. */
export function getSessionId() {
  // Missing or corrupt storage starts a fresh session, never an old fallback ID.
  return (readSessionRecord() ?? createSessionRecord()).id
}

function onAppStateChanged(state: AppStateStatus) {
  const existing = readSessionRecord()
  if (
    !existing ||
    (state === 'active' && isSessionIdExpired(existing.lastEventAt))
  ) {
    createSessionRecord()
    return
  }
  device.set(['analyticsSession'], {...existing, lastEventAt: Date.now()})
}

// Web activity belongs to the centrally mounted hook, not RN Web AppState.
if (env.IS_NATIVE) {
  onAppStateChanged('active')
  onAppStateChange(onAppStateChanged)
}
