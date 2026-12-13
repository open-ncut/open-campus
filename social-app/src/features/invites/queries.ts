import {
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'

import {useCampusXrpc} from '#/lib/campus-xrpc'
import {STALE} from '#/state/queries'
import {createQueryKey} from '#/state/queries/util'
import {useSession} from '#/state/session'
import {
  createInvite,
  getInviteStatus,
  revokeInvite,
  validateInvite,
} from './api'

export function inviteStatusQueryKey(did?: string) {
  return createQueryKey('invite-codes', {did: did ?? ''})
}

export function validateInviteQueryKey(code: string) {
  return createQueryKey('invite-validate', {code})
}

export function useInfiniteInviteStatusQuery(limit?: number) {
  const {hasSession, currentAccount} = useSession()
  const {client, hasAuth} = useCampusXrpc()
  const did = currentAccount?.did

  return useInfiniteQuery({
    queryKey: inviteStatusQueryKey(did),
    queryFn: ({pageParam}) =>
      getInviteStatus(
        client,
        pageParam || limit !== undefined
          ? {cursor: pageParam, limit}
          : undefined,
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: lastPage => lastPage.cursor ?? undefined,
    enabled: hasSession && hasAuth,
  })
}

export function useCreateInviteMutation() {
  const {currentAccount} = useSession()
  const {client} = useCampusXrpc()
  const queryClient = useQueryClient()
  const did = currentAccount?.did

  return useMutation({
    mutationFn: () => createInvite(client),
    onSuccess: () => {
      void queryClient.invalidateQueries({
        queryKey: inviteStatusQueryKey(did),
      })
    },
  })
}

export function useRevokeInviteMutation() {
  const {currentAccount} = useSession()
  const {client} = useCampusXrpc()
  const queryClient = useQueryClient()
  const did = currentAccount?.did

  return useMutation({
    mutationFn: (id: string) => revokeInvite(client, id),
    onSuccess: () => {
      void queryClient.invalidateQueries({
        queryKey: inviteStatusQueryKey(did),
      })
    },
  })
}

export function useValidateInviteQuery(code: string) {
  const {client} = useCampusXrpc()

  return useQuery({
    queryKey: validateInviteQueryKey(code),
    queryFn: () => validateInvite(code, {client}),
    enabled: Boolean(code),
    staleTime: STALE.SECONDS.FIFTEEN,
    retry: false,
  })
}
