import {type Client} from '@atproto/lex'
import {type QueryClient, useQuery} from '@tanstack/react-query'

import {STALE} from '#/state/queries'
import {createQueryKey} from '#/state/queries/query-key'
import {usePdsClient} from '#/state/session'
import {type app} from '#/lexicons'
import {main as appBskyActorGetPreferences} from '#/lexicons/app/bsky/actor/getPreferences'

/**
 * Raw preferences keep unknown preference entries (such as the Open Campus
 * accent and content filter entries) that the structured preferences query
 * drops. Kept separate from `preferencesQueryKey` so both raw readers share one
 * fetch.
 */
export const rawPreferencesQueryKey = createQueryKey('rawPreferences', {})

const inflightActorPreferences = new WeakMap<
  Client,
  Promise<app.bsky.actor.defs.Preferences>
>()

export function callGetActorPreferencesDeduped(
  client: Client,
): Promise<app.bsky.actor.defs.Preferences> {
  const existing = inflightActorPreferences.get(client)
  if (existing) {
    return existing
  }
  const promise = client
    .call(appBskyActorGetPreferences)
    .then(res => res.preferences)
    .finally(() => {
      if (inflightActorPreferences.get(client) === promise) {
        inflightActorPreferences.delete(client)
      }
    })
  inflightActorPreferences.set(client, promise)
  return promise
}

function rawPreferencesQueryOptions(client: Client) {
  return {
    queryKey: rawPreferencesQueryKey,
    staleTime: STALE.MINUTES.FIVE,
    queryFn: () => callGetActorPreferencesDeduped(client),
  }
}

/**
 * Reads the shared raw preferences query, reusing cached or in-flight data.
 */
export function fetchRawPreferences(queryClient: QueryClient, client: Client) {
  return queryClient.fetchQuery(rawPreferencesQueryOptions(client))
}

export function useRawPreferencesQuery() {
  const client = usePdsClient()
  return useQuery({
    ...rawPreferencesQueryOptions(client),
    enabled: Boolean(client.did),
  })
}
