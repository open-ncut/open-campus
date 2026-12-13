import {describe, expect, it, jest} from '@jest/globals'

import {
  type CampusXrpcClient,
  CampusXrpcError,
  campusXrpcFetch,
} from '#/lib/campus-xrpc'
import {OPEN_CAMPUS_SERVICE} from '#/lib/constants'
import {NotAuthenticatedError} from '#/state/session/clients'
import {networkAwareFetch} from '#/state/session/network'

jest.mock('#/state/session/network', () => ({
  networkAwareFetch: jest.fn(),
}))

jest.mock('#/state/session', () => ({
  useMaybePdsClient: jest.fn(),
}))

const mockNetworkAwareFetch = networkAwareFetch as jest.MockedFunction<
  typeof networkAwareFetch
>

function makeResponse(
  status: number,
  body: unknown,
  options?: {rawText?: string},
): Response {
  const text =
    options?.rawText !== undefined
      ? options.rawText
      : body !== undefined
        ? JSON.stringify(body)
        : ''
  return {
    ok: status >= 200 && status < 300,
    status,
    text: jest.fn<() => Promise<string>>().mockResolvedValue(text),
  } as unknown as Response
}

function makeMockClient(
  fetchHandler: jest.MockedFunction<
    CampusXrpcClient extends infer T
      ? T extends {agent: infer A}
        ? A extends {fetchHandler: infer F}
          ? F
          : never
        : never
      : never
  >,
): NonNullable<CampusXrpcClient> {
  return {
    agent: {
      did: 'did:plc:alice',
      fetchHandler,
    },
  }
}

describe('campusXrpcFetch', () => {
  beforeEach(() => {
    mockNetworkAwareFetch.mockReset()
  })

  it('delegates authenticated GET and POST calls to client.agent.fetchHandler', async () => {
    const fetchHandler =
      jest.fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
    fetchHandler.mockResolvedValueOnce(makeResponse(200, {items: [1]}))
    const client = makeMockClient(fetchHandler)

    const getRes = await campusXrpcFetch<{items: number[]}>({
      path: '/xrpc/app.openncut.invite.getStatus',
      params: {limit: 10, cursor: undefined, includeUsed: true},
      client,
    })

    expect(getRes).toEqual({items: [1]})
    expect(fetchHandler).toHaveBeenCalledWith(
      '/xrpc/app.openncut.invite.getStatus?limit=10&includeUsed=true',
      {
        method: 'GET',
        headers: undefined,
        body: undefined,
        signal: undefined,
      },
    )

    fetchHandler.mockResolvedValueOnce(makeResponse(200, {ok: true}))
    const postRes = await campusXrpcFetch<{ok: boolean}>({
      path: '/xrpc/app.openncut.invite.revoke',
      method: 'POST',
      body: {id: 'inv-1'},
      client,
    })

    expect(postRes).toEqual({ok: true})
    expect(fetchHandler).toHaveBeenLastCalledWith(
      '/xrpc/app.openncut.invite.revoke',
      {
        method: 'POST',
        headers: {'Content-Type': 'application/json'},
        body: JSON.stringify({id: 'inv-1'}),
        signal: undefined,
      },
    )
    expect(mockNetworkAwareFetch).not.toHaveBeenCalled()
  })

  it('throws AuthenticationRequired before network I/O when auth is required without a client', async () => {
    await expect(
      campusXrpcFetch({
        path: '/xrpc/app.openncut.invite.getStatus',
        client: null,
      }),
    ).rejects.toMatchObject({
      name: 'CampusXrpcError',
      code: 'AuthenticationRequired',
      status: 401,
    })
    expect(mockNetworkAwareFetch).not.toHaveBeenCalled()
  })

  it('maps NotAuthenticatedError from fetchHandler to AuthenticationRequired', async () => {
    const fetchHandler = jest
      .fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
      .mockRejectedValueOnce(new NotAuthenticatedError())
    const client = makeMockClient(fetchHandler)

    await expect(
      campusXrpcFetch({
        path: '/xrpc/app.openncut.invite.create',
        method: 'POST',
        body: {},
        client,
      }),
    ).rejects.toMatchObject({
      name: 'CampusXrpcError',
      code: 'AuthenticationRequired',
      status: 401,
    })
  })

  it('uses networkAwareFetch for unauthenticated requireAuth: false calls and prefers client when present', async () => {
    mockNetworkAwareFetch.mockResolvedValueOnce(
      makeResponse(200, {valid: true}),
    )

    const anonRes = await campusXrpcFetch<{valid: boolean}>({
      path: '/xrpc/app.openncut.invite.validate',
      method: 'POST',
      body: {code: 'OC-1234'},
      client: null,
      serviceUrl: 'https://campus.example///',
      requireAuth: false,
    })

    expect(anonRes).toEqual({valid: true})
    expect(mockNetworkAwareFetch).toHaveBeenCalledWith(
      'https://campus.example/xrpc/app.openncut.invite.validate',
      {
        method: 'POST',
        headers: {'Content-Type': 'application/json'},
        body: JSON.stringify({code: 'OC-1234'}),
        signal: undefined,
      },
    )

    mockNetworkAwareFetch.mockResolvedValueOnce(
      makeResponse(200, {valid: false, reason: 'expired'}),
    )
    await campusXrpcFetch({
      path: '/xrpc/app.openncut.invite.validate',
      method: 'POST',
      body: {code: 'OC-9999'},
      requireAuth: false,
    })
    const expectedBase = OPEN_CAMPUS_SERVICE.replace(/\/+$/, '')
    expect(mockNetworkAwareFetch).toHaveBeenLastCalledWith(
      `${expectedBase}/xrpc/app.openncut.invite.validate`,
      expect.any(Object),
    )

    const fetchHandler = jest
      .fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
      .mockResolvedValueOnce(makeResponse(200, {valid: true}))
    const client = makeMockClient(fetchHandler)
    await campusXrpcFetch({
      path: '/xrpc/app.openncut.invite.validate',
      method: 'POST',
      body: {code: 'OC-5678'},
      client,
      requireAuth: false,
    })
    expect(fetchHandler).toHaveBeenCalledTimes(1)
  })

  it('parses JSON and plain-text error responses and handles network failures', async () => {
    mockNetworkAwareFetch.mockResolvedValueOnce(
      makeResponse(400, {
        error: 'InvalidCode',
        message: 'Code not found',
      }),
    )

    await expect(
      campusXrpcFetch({
        path: '/xrpc/app.openncut.invite.validate',
        method: 'POST',
        body: {code: 'BAD'},
        requireAuth: false,
      }),
    ).rejects.toEqual(
      expect.objectContaining({
        name: 'CampusXrpcError',
        code: 'InvalidCode',
        message: 'Code not found',
        status: 400,
      }),
    )

    mockNetworkAwareFetch.mockResolvedValueOnce(
      makeResponse(502, undefined, {rawText: 'Bad Gateway'}),
    )
    await expect(
      campusXrpcFetch({
        path: '/xrpc/org.openncut.migration.searchShadow',
        requireAuth: false,
      }),
    ).rejects.toMatchObject({
      name: 'CampusXrpcError',
      message: 'Bad Gateway',
      status: 502,
      code: undefined,
    })

    mockNetworkAwareFetch.mockResolvedValueOnce(
      makeResponse(500, undefined, {rawText: ''}),
    )
    await expect(
      campusXrpcFetch({
        path: '/xrpc/org.openncut.migration.searchShadow',
        requireAuth: false,
      }),
    ).rejects.toBeInstanceOf(CampusXrpcError)

    mockNetworkAwareFetch.mockRejectedValueOnce(
      new TypeError('Failed to fetch'),
    )
    await expect(
      campusXrpcFetch({
        path: '/xrpc/org.openncut.migration.searchShadow',
        requireAuth: false,
      }),
    ).rejects.toMatchObject({
      name: 'CampusXrpcError',
      code: 'NetworkError',
      message: 'Network request failed',
    })
  })
})
