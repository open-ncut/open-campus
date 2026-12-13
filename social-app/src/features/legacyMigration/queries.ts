import {useLingui} from '@lingui/react/macro'
import {useMutation, useQuery, useQueryClient} from '@tanstack/react-query'

import {useCampusXrpc} from '#/lib/campus-xrpc'
import {useHaptics} from '#/lib/haptics'
import {cleanError} from '#/lib/strings/errors'
import {STALE} from '#/state/queries'
import {createQueryKey} from '#/state/queries/util'
import {useSession} from '#/state/session'
import * as Toast from '#/components/Toast'
import {
  createMigrationChallenge,
  type LegacyBinding,
  type LegacyPlatform,
  listLegacyBindings,
  type MigrationAction,
  searchShadows,
  type SyncMode,
  updateLegacySyncMode,
  verifyAndApplyMigration,
} from './api'

export const LEGACY_BINDINGS_RQKEY_ROOT = 'legacy-bindings'
export const LEGACY_SHADOWS_RQKEY_ROOT = 'legacy-shadows'

export function legacyBindingsQueryKey(did?: string) {
  return createQueryKey(LEGACY_BINDINGS_RQKEY_ROOT, {did: did ?? ''})
}

export function legacyShadowsQueryKey(
  platform: 'all' | LegacyPlatform,
  q: string,
) {
  return createQueryKey(LEGACY_SHADOWS_RQKEY_ROOT, {platform, q})
}

export function useLegacyBindingsQuery(enabled = true) {
  const {client, hasAuth} = useCampusXrpc()
  const {currentAccount} = useSession()

  return useQuery<LegacyBinding[]>({
    queryKey: legacyBindingsQueryKey(currentAccount?.did),
    queryFn: () => listLegacyBindings(client),
    enabled: enabled && hasAuth,
    staleTime: STALE.SECONDS.THIRTY,
  })
}

export function useLegacyShadowsQuery(
  params: {q: string; platform: 'all' | LegacyPlatform; limit?: number},
  enabled = true,
) {
  const {currentAccount} = useSession()

  return useQuery({
    queryKey: legacyShadowsQueryKey(params.platform, params.q),
    queryFn: ({signal}) =>
      searchShadows(
        {
          q: params.q.trim() || undefined,
          platform: params.platform === 'all' ? undefined : params.platform,
          limit: params.limit ?? 50,
        },
        {serviceUrl: currentAccount?.service, signal},
      ),
    enabled,
    staleTime: STALE.SECONDS.FIFTEEN,
  })
}

export function useUpdateLegacySyncModeMutation() {
  const {t: l} = useLingui()
  const haptics = useHaptics()
  const queryClient = useQueryClient()
  const {client} = useCampusXrpc()
  const {currentAccount} = useSession()
  const queryKey = legacyBindingsQueryKey(currentAccount?.did)

  return useMutation({
    mutationFn: (input: {
      platform: LegacyPlatform
      externalUid: string
      syncMode?: SyncMode
      showHeritageBadge?: boolean
    }) => updateLegacySyncMode(client, input),
    onMutate: async input => {
      await queryClient.cancelQueries({queryKey})
      const previous = queryClient.getQueryData<LegacyBinding[]>(queryKey)
      queryClient.setQueryData<LegacyBinding[]>(queryKey, old =>
        old?.map(item =>
          item.platform === input.platform &&
          item.externalUid === input.externalUid
            ? {
                ...item,
                syncMode: input.syncMode ?? item.syncMode,
                showHeritageBadge:
                  input.showHeritageBadge ?? item.showHeritageBadge,
              }
            : item,
        ),
      )
      return {previous}
    },
    onError: (err, _input, context) => {
      if (context?.previous) {
        queryClient.setQueryData(queryKey, context.previous)
      }
      haptics.error()
      Toast.show(cleanError(err) || l`Could not update sync settings`, {
        type: 'error',
      })
    },
    onSettled: () => {
      void queryClient.invalidateQueries({queryKey})
      void queryClient.invalidateQueries({
        queryKey: [LEGACY_SHADOWS_RQKEY_ROOT],
      })
    },
  })
}

export function useCreateMigrationChallengeMutation() {
  const {client} = useCampusXrpc()
  const {currentAccount} = useSession()

  return useMutation({
    mutationFn: (input: {
      platform: LegacyPlatform
      externalUid: string
      action: MigrationAction
      targetPostId?: string
    }) => createMigrationChallenge(client, input, currentAccount?.service),
  })
}

export function useVerifyAndApplyMigrationMutation() {
  const {client} = useCampusXrpc()
  const {currentAccount} = useSession()

  return useMutation({
    mutationFn: (input: Parameters<typeof verifyAndApplyMigration>[1]) =>
      verifyAndApplyMigration(client, input, currentAccount?.service),
  })
}
