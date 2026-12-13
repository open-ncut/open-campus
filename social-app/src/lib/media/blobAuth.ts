import {OPEN_CAMPUS_SERVICE} from '#/lib/constants'
import {IS_NATIVE} from '#/env'

let blobAccessToken: string | undefined
const listeners = new Set<() => void>()

export function getBlobAccessToken(): string | undefined {
  return blobAccessToken
}

export function setBlobAccessToken(token?: string): void {
  const next = token || undefined
  if (next === blobAccessToken) {
    return
  }
  blobAccessToken = next
  listeners.forEach(listener => listener())
}

export function subscribeBlobAccessToken(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function getServiceOrigin(): string | undefined {
  try {
    const origin = new URL(OPEN_CAMPUS_SERVICE).origin
    return origin && origin !== 'null' ? origin : undefined
  } catch {
    return undefined
  }
}

export function isLocalBlobUri(uri: string): boolean {
  if (!uri || !uri.trim()) {
    return false
  }
  const serviceOrigin = getServiceOrigin()
  if (!serviceOrigin) {
    return false
  }
  try {
    const url = new URL(uri, OPEN_CAMPUS_SERVICE)
    return url.origin === serviceOrigin && url.pathname.startsWith('/blobs/')
  } catch {
    return false
  }
}

type BlobAuthSourceObject = {
  uri?: string
  headers?: Record<string, string>
}

export type WithBlobAuthResult<T> = T extends string
  ? string | {uri: string; headers: Record<string, string>}
  : T extends readonly (infer U)[]
    ? Array<
        U extends string
          ? string | {uri: string; headers: Record<string, string>}
          : U
      >
    : T

function withBlobAuthItem(item: unknown, token: string): unknown {
  if (typeof item === 'string') {
    if (!isLocalBlobUri(item)) {
      return item
    }
    return {
      uri: item,
      headers: {
        Authorization: `Bearer ${token}`,
      },
    }
  }
  if (
    item != null &&
    typeof item === 'object' &&
    !Array.isArray(item) &&
    'uri' in item &&
    typeof (item as BlobAuthSourceObject).uri === 'string' &&
    isLocalBlobUri((item as BlobAuthSourceObject).uri!)
  ) {
    const src = item as BlobAuthSourceObject
    return {
      ...src,
      headers: {
        ...src.headers,
        Authorization: `Bearer ${token}`,
      },
    }
  }
  return item
}

export function withBlobAuth<T>(
  source: T,
  token?: string,
): WithBlobAuthResult<T> {
  if (!IS_NATIVE || !token || source == null) {
    return source as WithBlobAuthResult<T>
  }
  if (Array.isArray(source)) {
    let changed = false
    const next = source.map(entry => {
      const mapped = withBlobAuthItem(entry, token)
      if (mapped !== entry) {
        changed = true
      }
      return mapped
    })
    return (changed ? next : source) as WithBlobAuthResult<T>
  }
  return withBlobAuthItem(source, token) as WithBlobAuthResult<T>
}
