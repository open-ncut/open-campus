/**
 * Lightweight local implementations of the runtime helpers this app uses from
 * `@atproto/common-web`.
 *
 * Importing from the package's root barrel also loads its zod schemas (and a
 * nested zod v3), so keep these closely matching the upstream implementations
 * without pulling in that dependency.
 */

const S32_CHAR = '234567abcdefghijklmnopqrstuvwxyz'

function s32encode(i: number): string {
  let s = ''
  while (i) {
    const c = i % 32
    i = Math.floor(i / 32)
    s = S32_CHAR.charAt(c) + s
  }
  return s
}

function s32decode(s: string): number {
  let i = 0
  for (const c of s) {
    i = i * 32 + S32_CHAR.indexOf(c)
  }
  return i
}

// TID
// ===

const TID_LEN = 13

let lastTimestamp = 0
let timestampCount = 0
let clockid: number | null = null

function dedash(str: string) {
  return str.replaceAll('-', '')
}

export class TID {
  str: string

  constructor(str: string) {
    const noDashes = dedash(str)
    if (noDashes.length !== TID_LEN) {
      throw new Error(`Poorly formatted TID: ${noDashes.length} length`)
    }
    this.str = noDashes
  }

  static next(prev?: TID): TID {
    // javascript does not have microsecond precision
    // instead, we append a counter to the timestamp to indicate if multiple timestamps were created within the same millisecond
    // take max of current time & last timestamp to prevent tids moving backwards if system clock drifts backwards
    const time = Math.max(Date.now(), lastTimestamp)
    if (time === lastTimestamp) {
      timestampCount++
    }
    lastTimestamp = time
    const timestamp = time * 1000 + timestampCount
    // the bottom 32 clock ids can be randomized & are not guaranteed to be collision resistant
    // we use the same clockid for all tids coming from this machine
    if (clockid === null) {
      clockid = Math.floor(Math.random() * 32)
    }
    const tid = TID.fromTime(timestamp, clockid)
    if (!prev || tid.newerThan(prev)) {
      return tid
    }
    return TID.fromTime(prev.timestamp() + 1, clockid)
  }

  static nextStr(prev?: string): string {
    return TID.next(prev ? new TID(prev) : undefined).toString()
  }

  static fromTime(timestamp: number, clockid: number): TID {
    // base32 encode with encoding variant sort (s32)
    const str = `${s32encode(timestamp)}${s32encode(clockid).padStart(2, '2')}`
    return new TID(str)
  }

  static fromStr(str: string): TID {
    return new TID(str)
  }

  static oldestFirst(a: TID, b: TID): number {
    return a.compareTo(b)
  }

  static newestFirst(a: TID, b: TID): number {
    return b.compareTo(a)
  }

  static is(str: string): boolean {
    return dedash(str).length === TID_LEN
  }

  timestamp(): number {
    return s32decode(this.str.slice(0, 11))
  }

  clockid(): number {
    return s32decode(this.str.slice(11, 13))
  }

  formatted(): string {
    const str = this.toString()
    return `${str.slice(0, 4)}-${str.slice(4, 7)}-${str.slice(7, 11)}-${str.slice(11, 13)}`
  }

  toString(): string {
    return this.str
  }

  // newer > older
  compareTo(other: TID): number {
    if (this.str > other.str) return 1
    if (this.str < other.str) return -1
    return 0
  }

  equals(other: TID): boolean {
    return this.str === other.str
  }

  newerThan(other: TID): boolean {
    return this.compareTo(other) > 0
  }

  olderThan(other: TID): boolean {
    return this.compareTo(other) < 0
  }
}

// retry
// =====

export type RetryOptions = {
  maxRetries?: number
  retryable?: (err: unknown) => boolean
  getWaitMs?: (n: number) => number | null
}

const wait = (ms: number) => {
  return new Promise<void>(res => setTimeout(res, ms))
}

export async function retry<T>(
  fn: () => Promise<T>,
  opts: RetryOptions = {},
): Promise<T> {
  const {maxRetries = 3, retryable = () => true, getWaitMs = backoffMs} = opts
  let retries = 0
  let doneError: unknown
  while (!doneError) {
    try {
      return await fn()
    } catch (err) {
      const waitMs = getWaitMs(retries)
      const willRetry =
        retries < maxRetries && waitMs !== null && retryable(err)
      if (willRetry) {
        retries += 1
        if (waitMs !== 0) {
          await wait(waitMs)
        }
      } else {
        doneError = err
      }
    }
  }
  throw doneError as Error
}

// Waits exponential backoff with max and jitter: ~100, ~200, ~400, ~800, ~1000, ~1000, ...
export function backoffMs(n: number, multiplier = 100, max = 1000) {
  const exponentialMs = Math.pow(2, n) * multiplier
  const ms = Math.min(exponentialMs, max)
  return jitter(ms)
}

// Adds randomness +/-15% of value
function jitter(value: number) {
  const delta = value * 0.15
  return value + randomRange(-delta, delta)
}

function randomRange(from: number, to: number) {
  const rand = Math.random() * (to - from)
  return rand + from
}

// util
// ====

export function chunkArray<T>(arr: T[], chunkSize: number): T[][] {
  return arr.reduce<T[][]>((acc, cur, i) => {
    const chunkI = Math.floor(i / chunkSize)
    if (!acc[chunkI]) {
      acc[chunkI] = []
    }
    acc[chunkI].push(cur)
    return acc
  }, [])
}

// did-doc
// =======

export interface DidVerificationMethod {
  id: string
  type: string
  controller: string
  publicKeyJwk?: Record<string, unknown>
  publicKeyMultibase?: string
}

export interface DidService {
  id: string
  type: string
  serviceEndpoint: string | Record<string, unknown>
}

export interface DidDocument {
  '@context'?: 'https://www.w3.org/ns/did/v1' | string[]
  id: string
  alsoKnownAs?: string[]
  verificationMethod?: DidVerificationMethod[]
  authentication?: (string | DidVerificationMethod)[]
  service?: DidService[]
}

function findItemById(
  doc: DidDocument,
  type: 'service',
  id: string,
): DidService | undefined {
  // /!\ Hot path
  const items = doc[type]
  if (items) {
    for (let i = 0; i < items.length; i++) {
      const item = items[i]
      const itemId = item.id
      if (
        itemId[0] === '#'
          ? itemId === id
          : // Optimized version of: itemId === `${doc.id}${id}`
            itemId.length === doc.id.length + id.length &&
            itemId[doc.id.length] === '#' &&
            itemId.endsWith(id) &&
            itemId.startsWith(doc.id) // <== We could probably skip this check
      ) {
        return item
      }
    }
  }
  return undefined
}

// Check protocol and hostname to prevent potential SSRF
function validateUrl(urlStr: string): string | undefined {
  if (!urlStr.startsWith('http://') && !urlStr.startsWith('https://')) {
    return undefined
  }
  if (!canParseUrl(urlStr)) {
    return undefined
  }
  return urlStr
}

const canParseUrl = (urlStr: string): boolean => {
  if (typeof URL.canParse === 'function') {
    return URL.canParse(urlStr)
  }
  // URL.canParse is not available in Node.js < 18.17.0
  try {
    new URL(urlStr)
    return true
  } catch {
    return false
  }
}

export function getPdsEndpoint(doc: DidDocument): string | undefined {
  const service = findItemById(doc, 'service', '#atproto_pds')
  if (!service) {
    return undefined
  }
  if (service.type !== 'AtprotoPersonalDataServer') {
    return undefined
  }
  if (typeof service.serviceEndpoint !== 'string') {
    return undefined
  }
  return validateUrl(service.serviceEndpoint)
}
