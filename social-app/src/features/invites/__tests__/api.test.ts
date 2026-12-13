import {describe, expect, it, jest} from '@jest/globals'

import {type CampusXrpcClient, CampusXrpcError} from '#/lib/campus-xrpc'
import {networkAwareFetch} from '#/state/session/network'
import {
  createInvite,
  getInviteCodeStatus,
  getInviteStatus,
  revokeInvite,
  validateInvite,
} from '#/features/invites/api'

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

function makeClient(
  fetchHandler: jest.MockedFunction<
    (path: `/${string}`, init: RequestInit) => Promise<Response>
  >,
): NonNullable<CampusXrpcClient> {
  return {
    agent: {
      did: 'did:plc:alice',
      fetchHandler,
    },
  }
}

describe('invites api', () => {
  beforeEach(() => {
    mockNetworkAwareFetch.mockReset()
  })

  describe('getInviteCodeStatus', () => {
    const nowMs = Date.parse('2026-12-10T00:00:00Z')

    it('classifies used, revoked, expired, and available codes', () => {
      expect(
        getInviteCodeStatus(
          {
            id: '1',
            prefix: 'OC-1',
            createdAt: '2026-12-01T00:00:00Z',
            expiresAt: '2026-12-31T00:00:00Z',
            usedAt: '2026-12-05T00:00:00Z',
          },
          nowMs,
        ),
      ).toBe('used')

      expect(
        getInviteCodeStatus(
          {
            id: '2',
            prefix: 'OC-2',
            createdAt: '2026-12-01T00:00:00Z',
            expiresAt: '2026-12-31T00:00:00Z',
            revokedAt: '2026-12-05T00:00:00Z',
          },
          nowMs,
        ),
      ).toBe('revoked')

      expect(
        getInviteCodeStatus(
          {
            id: '3',
            prefix: 'OC-3',
            createdAt: '2026-11-01T00:00:00Z',
            expiresAt: '2026-12-05T00:00:00Z',
          },
          nowMs,
        ),
      ).toBe('expired')

      expect(
        getInviteCodeStatus(
          {
            id: '4',
            prefix: 'OC-4',
            createdAt: '2026-12-01T00:00:00Z',
            expiresAt: '2026-12-31T00:00:00Z',
          },
          nowMs,
        ),
      ).toBe('available')

      expect(
        getInviteCodeStatus(
          {
            id: '5',
            prefix: 'OC-5',
            status: 'active',
            createdAt: '2026-11-01T00:00:00Z',
            expiresAt: '2026-12-05T00:00:00Z',
          },
          nowMs,
        ),
      ).toBe('available')

      expect(
        getInviteCodeStatus(
          {
            id: '6',
            prefix: 'OC-6',
            status: 'expired',
            createdAt: '2026-12-01T00:00:00Z',
            expiresAt: '2026-12-31T00:00:00Z',
          },
          nowMs,
        ),
      ).toBe('expired')
    })
  })

  describe('getInviteStatus', () => {
    it('fetches via session agent fetchHandler', async () => {
      const payload = {
        period: '2026-12',
        limit: 2,
        remaining: 1,
        codes: [],
      }
      const fetchHandler = jest
        .fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
        .mockResolvedValueOnce(makeResponse(200, payload))

      const res = await getInviteStatus(makeClient(fetchHandler))

      expect(res).toEqual(payload)
      expect(fetchHandler).toHaveBeenCalledWith(
        '/xrpc/app.openncut.invite.getStatus',
        {
          method: 'GET',
          headers: undefined,
          body: undefined,
          signal: undefined,
        },
      )
    })

    it('forwards pagination limit and cursor parameters when provided', async () => {
      const payload = {
        period: '2026-12',
        limit: 2,
        remaining: 0,
        codes: [],
        cursor: 'next-page',
      }
      const fetchHandler = jest
        .fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
        .mockResolvedValueOnce(makeResponse(200, payload))

      const res = await getInviteStatus(makeClient(fetchHandler), {
        limit: 10,
        cursor: 'page-1',
      })

      expect(res).toEqual(payload)
      expect(fetchHandler).toHaveBeenCalledWith(
        '/xrpc/app.openncut.invite.getStatus?limit=10&cursor=page-1',
        {
          method: 'GET',
          headers: undefined,
          body: undefined,
          signal: undefined,
        },
      )
    })

    it('rejects with AuthenticationRequired when client is missing', async () => {
      await expect(getInviteStatus(null)).rejects.toMatchObject({
        name: 'CampusXrpcError',
        code: 'AuthenticationRequired',
      })
    })
  })

  describe('createInvite', () => {
    it('posts through session agent and returns plaintext code', async () => {
      const payload = {
        code: 'OC-7K9M-2P4Q-8R3T',
        id: 'inv-2',
        prefix: 'OC-7K9M',
        expiresAt: '2027-01-06T00:00:00Z',
        remaining: 1,
      }
      const fetchHandler = jest
        .fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
        .mockResolvedValueOnce(makeResponse(200, payload))

      const res = await createInvite(makeClient(fetchHandler))

      expect(res).toEqual(payload)
      expect(fetchHandler).toHaveBeenCalledWith(
        '/xrpc/app.openncut.invite.create',
        {
          method: 'POST',
          headers: {'Content-Type': 'application/json'},
          body: JSON.stringify({}),
          signal: undefined,
        },
      )
    })

    it('propagates InviteQuotaExceeded on 400', async () => {
      const fetchHandler = jest
        .fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
        .mockResolvedValueOnce(
          makeResponse(400, {
            error: 'InviteQuotaExceeded',
            message: 'Monthly invite quota exceeded',
          }),
        )

      await expect(createInvite(makeClient(fetchHandler))).rejects.toEqual(
        expect.objectContaining({
          name: 'CampusXrpcError',
          code: 'InviteQuotaExceeded',
          status: 400,
          message: 'Monthly invite quota exceeded',
        }),
      )
    })
  })

  describe('revokeInvite', () => {
    it.each([
      ['InviteCannotRevoke', 'Invite code not found or cannot be revoked'],
      ['InviteAlreadyUsed', 'Used invite code cannot be revoked'],
      ['InviteAlreadyRevoked', 'Invite code is already revoked'],
    ])('propagates 409 conflict code %s', async (errorCode, message) => {
      const fetchHandler = jest
        .fn<(path: `/${string}`, init: RequestInit) => Promise<Response>>()
        .mockResolvedValueOnce(makeResponse(409, {error: errorCode, message}))

      await expect(
        revokeInvite(makeClient(fetchHandler), 'inv-99'),
      ).rejects.toMatchObject({
        name: 'CampusXrpcError',
        code: errorCode,
        status: 409,
        message,
      })
    })
  })

  describe('validateInvite', () => {
    it('sends anonymous POST without Authorization header when unauthenticated', async () => {
      mockNetworkAwareFetch.mockResolvedValueOnce(
        makeResponse(200, {valid: true}),
      )

      const res = await validateInvite('OC-7K9M-2P4Q-8R3T', {
        serviceUrl: 'https://campus.example',
      })

      expect(res).toEqual({valid: true})
      expect(mockNetworkAwareFetch).toHaveBeenCalledWith(
        'https://campus.example/xrpc/app.openncut.invite.validate',
        {
          method: 'POST',
          headers: {'Content-Type': 'application/json'},
          body: JSON.stringify({code: 'OC-7K9M-2P4Q-8R3T'}),
          signal: undefined,
        },
      )
    })

    it('handles non-JSON 502 error response gracefully', async () => {
      mockNetworkAwareFetch.mockResolvedValueOnce(
        makeResponse(502, undefined, {rawText: ''}),
      )

      await expect(
        validateInvite('OC-7K9M-2P4Q-8R3T', {
          serviceUrl: 'https://campus.example',
        }),
      ).rejects.toBeInstanceOf(CampusXrpcError)
    })
  })
})
