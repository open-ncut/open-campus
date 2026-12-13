import {beforeEach, describe, expect, it, jest} from '@jest/globals'

import {type SessionAccount} from '#/state/session/types'

const mockSessionFetch = jest.fn<typeof fetch>()

jest.mock('#/state/session/network', () => ({
  sessionFetch: (...args: Parameters<typeof fetch>) =>
    mockSessionFetch(...args),
}))

// Keep the module graph small: util.ts imports the persisted store and the
// notification helpers, neither of which this test exercises.
jest.mock('#/state/persisted', () => ({get: () => ({accounts: []})}))
jest.mock('#/lib/lexClient', () => ({createLexClient: jest.fn()}))
jest.mock('#/lib/notifications/notifications', () => ({}))

import {revokeRemoteSession} from '../util'

function account(overrides: Partial<SessionAccount> = {}): SessionAccount {
  return {
    service: 'http://localhost:3000',
    did: 'did:web:alice.test',
    handle: 'alice.campus.local',
    refreshJwt: 'refresh-token',
    ...overrides,
  }
}

describe('revokeRemoteSession', () => {
  beforeEach(() => {
    mockSessionFetch.mockReset()
    mockSessionFetch.mockResolvedValue(new Response('{}', {status: 200}))
  })

  it('posts deleteSession with the stored refresh token', async () => {
    await revokeRemoteSession(account())

    expect(mockSessionFetch).toHaveBeenCalledTimes(1)
    const [url, init] = mockSessionFetch.mock.calls[0]
    const urlString =
      typeof url === 'string' ? url : url instanceof URL ? url.href : url.url
    expect(urlString).toBe(
      'http://localhost:3000/xrpc/com.atproto.server.deleteSession',
    )
    expect(init).toMatchObject({
      method: 'POST',
      headers: {Authorization: 'Bearer refresh-token'},
    })
  })

  it('does nothing when the account has no refresh token', async () => {
    await revokeRemoteSession(account({refreshJwt: undefined}))
    expect(mockSessionFetch).not.toHaveBeenCalled()
  })

  it('swallows network failures so local logout still completes', async () => {
    mockSessionFetch.mockRejectedValueOnce(new Error('offline'))
    await expect(revokeRemoteSession(account())).resolves.toBeUndefined()
  })
})
