import {useQuery} from '@tanstack/react-query'

import {useCampusXrpc} from '#/lib/campus-xrpc'
import {STALE} from '#/state/queries'
import {createQueryKey} from '#/state/queries/util'
import {useSession} from '#/state/session'
import {createShareCard, resolveShareCard} from './api'

export function shareCardQueryKey(postUri: string, did?: string) {
  return createQueryKey('share-card', {postUri, did: did ?? ''})
}

export function resolveShareCardQueryKey(cardId: string) {
  return createQueryKey('resolve-share-card', {cardId})
}

export function useCreateShareCardQuery(postUri: string, enabled: boolean) {
  const {client, hasAuth} = useCampusXrpc()
  const {currentAccount} = useSession()

  return useQuery({
    queryKey: shareCardQueryKey(postUri, currentAccount?.did),
    queryFn: ({signal}) =>
      createShareCard(client, postUri, {
        serviceUrl: currentAccount?.service,
        signal,
      }),
    enabled: enabled && hasAuth,
    staleTime: STALE.MINUTES.FIVE,
    retry: false,
  })
}

export function useResolveShareCardQuery(cardId: string) {
  const {client} = useCampusXrpc()
  const {currentAccount} = useSession()

  return useQuery({
    queryKey: resolveShareCardQueryKey(cardId),
    queryFn: ({signal}) =>
      resolveShareCard(cardId, {
        client,
        serviceUrl: currentAccount?.service,
        signal,
      }),
    enabled: Boolean(cardId),
    staleTime: STALE.MINUTES.FIVE,
    retry: false,
  })
}
