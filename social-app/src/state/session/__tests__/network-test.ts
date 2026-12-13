import {beforeEach, describe, expect, it, jest} from '@jest/globals'

const mockEmitNetworkConfirmed = jest.fn()
const mockEmitNetworkLost = jest.fn()

jest.mock('#/state/events', () => ({
  emitNetworkConfirmed: () => mockEmitNetworkConfirmed(),
  emitNetworkLost: () => mockEmitNetworkLost(),
}))

async function withMockedGlobalFetch(
  mockFetch: jest.Mock<typeof globalThis.fetch>,
  run: (mod: typeof import('../network')) => Promise<void>,
) {
  const originalFetch = globalThis.fetch
  globalThis.fetch = mockFetch
  try {
    await jest.isolateModulesAsync(async () => {
      const mod = require('../network') as typeof import('../network')
      await run(mod)
    })
  } finally {
    globalThis.fetch = originalFetch
  }
}

describe('sessionFetch and networkAwareFetch', () => {
  beforeEach(() => {
    mockEmitNetworkConfirmed.mockClear()
    mockEmitNetworkLost.mockClear()
  })

  it('sessionFetch sets credentials: include and preserves request init', async () => {
    const response = new Response('{}', {status: 200})
    const mockFetch = jest.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(response),
    )

    await withMockedGlobalFetch(mockFetch, async ({sessionFetch}) => {
      const res = await sessionFetch(
        'http://localhost:3000/xrpc/com.atproto.server.createSession',
        {
          method: 'POST',
          headers: {authorization: 'Bearer token'},
        },
      )

      expect(res).toBe(response)
      expect(mockFetch).toHaveBeenCalledTimes(1)
      expect(mockFetch).toHaveBeenCalledWith(
        'http://localhost:3000/xrpc/com.atproto.server.createSession',
        {
          method: 'POST',
          headers: {authorization: 'Bearer token'},
          credentials: 'include',
        },
      )
      expect(mockEmitNetworkConfirmed).toHaveBeenCalledTimes(1)
      expect(mockEmitNetworkLost).not.toHaveBeenCalled()
    })
  })

  it('sessionFetch sets credentials: include when init is omitted', async () => {
    const response = new Response('{}', {status: 200})
    const mockFetch = jest.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(response),
    )

    await withMockedGlobalFetch(mockFetch, async ({sessionFetch}) => {
      await sessionFetch(
        'http://localhost:3000/xrpc/com.atproto.server.getSession',
      )

      expect(mockFetch).toHaveBeenCalledWith(
        'http://localhost:3000/xrpc/com.atproto.server.getSession',
        {credentials: 'include'},
      )
    })
  })

  it('sessionFetch emits network lost and rethrows on network failure', async () => {
    const error = new TypeError('Network request failed')
    const mockFetch = jest.fn<typeof globalThis.fetch>(() =>
      Promise.reject(error),
    )

    await withMockedGlobalFetch(mockFetch, async ({sessionFetch}) => {
      await expect(
        sessionFetch(
          'http://localhost:3000/xrpc/com.atproto.server.getSession',
        ),
      ).rejects.toThrow('Network request failed')

      expect(mockEmitNetworkLost).toHaveBeenCalledTimes(1)
      expect(mockEmitNetworkConfirmed).not.toHaveBeenCalled()
    })
  })

  it('networkAwareFetch leaves credentials untouched for public reads', async () => {
    const response = new Response('{}', {status: 200})
    const mockFetch = jest.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(response),
    )

    await withMockedGlobalFetch(mockFetch, async ({networkAwareFetch}) => {
      await networkAwareFetch(
        'https://public.example/xrpc/com.atproto.server.describeServer',
        {method: 'GET'},
      )

      expect(mockFetch).toHaveBeenCalledWith(
        'https://public.example/xrpc/com.atproto.server.describeServer',
        {method: 'GET'},
      )
      expect(mockEmitNetworkConfirmed).toHaveBeenCalledTimes(1)
    })
  })
})
