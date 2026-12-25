import {t} from '@lingui/core/macro'
import {useMutation, useQuery, useQueryClient} from '@tanstack/react-query'

import {isRecordNotFoundError} from '#/lib/xrpc-error'
import {createQueryKey} from '#/state/queries/util'
import {usePdsClient, useSession} from '#/state/session'
import * as Toast from '#/components/Toast'
import {useAnalytics} from '#/analytics'
import {type app} from '#/lexicons'
import {
  $build as appBskyActorContentVisibilityDeclarationBuild,
  $parse as appBskyActorContentVisibilityDeclarationParse,
  main as appBskyActorContentVisibilityDeclaration,
} from '#/lexicons/app/bsky/actor/contentVisibilityDeclaration'

export const contentVisibilityQueryKey = (did: string) =>
  createQueryKey('content-visibility', {did})

export function useContentVisibilityQuery() {
  const client = usePdsClient()
  const {currentAccount} = useSession()
  const did = currentAccount?.did

  return useQuery({
    queryKey: contentVisibilityQueryKey(did ?? ''),
    queryFn: async () => {
      try {
        const response = await client.get(
          appBskyActorContentVisibilityDeclaration,
          {
            repo: did!,
            rkey: 'self',
          },
        )
        return appBskyActorContentVisibilityDeclarationParse(
          response.value,
        )
      } catch (error) {
        if (isRecordNotFoundError(error)) {
          return appBskyActorContentVisibilityDeclarationBuild({
            hideFromAlgorithmicRecommendations: false,
          })
        }
        throw error
      }
    },
    enabled: !!did,
  })
}

export function useContentVisibilityMutation() {
  const ax = useAnalytics()
  const client = usePdsClient()
  const {currentAccount} = useSession()
  const queryClient = useQueryClient()
  const did = currentAccount?.did
  const queryKey = contentVisibilityQueryKey(did ?? '')

  return useMutation({
    mutationFn: async (hideFromAlgorithmicRecommendations: boolean) => {
      if (!did) throw new Error('Not signed in')

      const record = appBskyActorContentVisibilityDeclarationBuild({
        hideFromAlgorithmicRecommendations,
      })
      await client.put(appBskyActorContentVisibilityDeclaration, record, {
        repo: did,
        rkey: 'self',
      })
      return record
    },
    onMutate: async hideFromAlgorithmicRecommendations => {
      await queryClient.cancelQueries({queryKey})
      const previous =
        queryClient.getQueryData<app.bsky.actor.contentVisibilityDeclaration.Main>(
          queryKey,
        )
      queryClient.setQueryData(
        queryKey,
        appBskyActorContentVisibilityDeclarationBuild({
          hideFromAlgorithmicRecommendations,
        }),
      )
      return {previous}
    },
    onError: (_error, _variables, context) => {
      queryClient.setQueryData(queryKey, context?.previous)
      Toast.show(t`Failed to update content visibility`)
    },
    onSuccess: (_record, hide) => {
      ax.metric('contentVisibility:algorithmicRecommendations:change', {hide})
    },
    onSettled: () => {
      void queryClient.invalidateQueries({queryKey})
    },
  })
}
