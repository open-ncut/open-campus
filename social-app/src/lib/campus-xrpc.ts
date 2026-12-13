import {type Client} from '@atproto/lex'

import {OPEN_CAMPUS_SERVICE} from '#/lib/constants'
import {useMaybePdsClient} from '#/state/session'
import {NotAuthenticatedError} from '#/state/session/clients'
import {networkAwareFetch} from '#/state/session/network'

export type CampusXrpcClient = Pick<Client, 'agent'> | null | undefined

/**
 * Error raised by Open Campus custom XRPC calls. `code` mirrors the server's
 * ATProto error name when available.
 */
export class CampusXrpcError extends Error {
  code?: string
  status?: number

  constructor(message: string, code?: string, status?: number) {
    super(message)
    this.name = 'CampusXrpcError'
    this.code = code
    this.status = status
  }
}

function normalizeBaseUrl(serviceUrl?: string): string {
  const raw = serviceUrl || String(OPEN_CAMPUS_SERVICE)
  return raw.replace(/\/+$/, '')
}

function buildPathWithParams(
  path: `/${string}`,
  params?: Record<string, string | number | boolean | undefined>,
): `/${string}` {
  if (!params) {
    return path
  }
  const qs = new URLSearchParams()
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined) {
      qs.set(key, String(value))
    }
  }
  const suffix = qs.toString()
  if (!suffix) {
    return path
  }
  const separator = path.includes('?') ? '&' : '?'
  return `${path}${separator}${suffix}`
}

/**
 * Executes an Open Campus custom XRPC request. Authenticated requests delegate
 * to the active session agent's `fetchHandler` so short-lived access tokens
 * refresh automatically and 401 session events stay synchronized.
 */
export async function campusXrpcFetch<T>({
  path,
  method = 'GET',
  params,
  body,
  client,
  serviceUrl,
  requireAuth = true,
  signal,
}: {
  path: `/${string}`
  method?: 'GET' | 'POST'
  params?: Record<string, string | number | boolean | undefined>
  body?: Record<string, unknown>
  client?: CampusXrpcClient
  serviceUrl?: string
  requireAuth?: boolean
  signal?: AbortSignal
}): Promise<T> {
  if (requireAuth && !client) {
    throw new CampusXrpcError(
      'Authentication required',
      'AuthenticationRequired',
      401,
    )
  }

  const fullPath = buildPathWithParams(path, params)
  const init: RequestInit = {
    method,
    headers:
      body !== undefined ? {'Content-Type': 'application/json'} : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
    signal,
  }

  let res: Response
  try {
    if (client) {
      res = await client.agent.fetchHandler(fullPath, init)
    } else {
      res = await networkAwareFetch(
        `${normalizeBaseUrl(serviceUrl)}${fullPath}`,
        init,
      )
    }
  } catch (err) {
    if (err instanceof NotAuthenticatedError) {
      throw new CampusXrpcError(
        'Authentication required',
        'AuthenticationRequired',
        401,
      )
    }
    if (err instanceof Error && err.name === 'AbortError') {
      throw err
    }
    throw new CampusXrpcError('Network request failed', 'NetworkError')
  }

  const text = await res.text()
  let parsed: Record<string, unknown> = {}
  if (text) {
    try {
      parsed = JSON.parse(text) as Record<string, unknown>
    } catch {
      parsed = {message: text}
    }
  }

  if (!res.ok) {
    const message =
      typeof parsed.message === 'string' && parsed.message.trim()
        ? parsed.message
        : `Request failed (${res.status})`
    const code =
      typeof parsed.error === 'string' && parsed.error.trim()
        ? parsed.error
        : undefined
    throw new CampusXrpcError(message, code, res.status)
  }

  return parsed as T
}

export function useCampusXrpc() {
  const client = useMaybePdsClient()
  return {
    client,
    hasAuth: Boolean(client),
  }
}
