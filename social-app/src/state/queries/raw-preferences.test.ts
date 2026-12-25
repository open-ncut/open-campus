import {type Client} from '@atproto/lex'
import {QueryClient} from '@tanstack/react-query'

import {fetchRawPreferences, rawPreferencesQueryKey} from './raw-preferences'

jest.mock('#/state/session', () => ({
  usePdsClient: jest.fn(),
}))

describe('raw preferences query', () => {
  it('uses a query key independent from structured preferences', () => {
    expect(rawPreferencesQueryKey[0]).toBe('rawPreferences')
    expect(rawPreferencesQueryKey[0]).not.toBe('getPreferences')
  })

  it('reuses cached raw preferences across callers', async () => {
    const queryClient = new QueryClient()
    const preferences = [
      {$type: 'app.bsky.actor.defs#adultContentPref', enabled: true},
    ]
    const call = jest.fn().mockResolvedValue({preferences})
    const client = {
      did: 'did:plc:test',
      call,
    } as unknown as Client

    await expect(fetchRawPreferences(queryClient, client)).resolves.toEqual(
      preferences,
    )
    await expect(fetchRawPreferences(queryClient, client)).resolves.toEqual(
      preferences,
    )

    expect(call).toHaveBeenCalledTimes(1)
  })

  it('dedupes in-flight raw preference requests', async () => {
    const queryClient = new QueryClient()
    const preferences = [{$type: 'social.opencampus.defs#contentFilterPref'}]
    let resolveFetch!: (value: {preferences: unknown[]}) => void
    const pending = new Promise<{preferences: unknown[]}>(resolve => {
      resolveFetch = resolve
    })
    const call = jest.fn(() => pending)
    const client = {
      did: 'did:plc:test',
      call,
    } as unknown as Client

    const first = fetchRawPreferences(queryClient, client)
    const second = fetchRawPreferences(queryClient, client)

    expect(call).toHaveBeenCalledTimes(1)
    resolveFetch({preferences})

    await expect(first).resolves.toEqual(preferences)
    await expect(second).resolves.toEqual(preferences)
  })
})
