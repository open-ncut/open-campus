import {useEffect} from 'react'
import {useInfiniteQuery, useQueryClient} from '@tanstack/react-query'

import {useMessagesEventBus} from '#/state/messages/events'
import {createQueryKey} from '#/state/queries/util'
import {useChatClient} from '#/state/session'
import {
  logApproveJoinRequest as chatBskyConvoDefsLogApproveJoinRequest,
  logIncomingJoinRequest as chatBskyConvoDefsLogIncomingJoinRequest,
  logRejectJoinRequest as chatBskyConvoDefsLogRejectJoinRequest,
} from '#/lexicons/chat/bsky/convo/defs'
import {
  main as chatBskyGroupListJoinRequests,
} from '#/lexicons/chat/bsky/group/listJoinRequests'
import * as bsky from '#/types/bsky'
import {STALE} from '..'

export const JOIN_REQUESTS_THRESHOLD = 20

const listJoinRequestsQueryKeyRoot = 'list-join-requests'

export const createListJoinRequestsQueryKey = (args: {convoId: string}) =>
  createQueryKey(listJoinRequestsQueryKeyRoot, args)

export function useListJoinRequestsQuery({
  convoId,
  enabled,
}: {
  convoId: string | undefined
  enabled?: boolean
}) {
  const client = useChatClient()
  const queryClient = useQueryClient()
  const messagesBus = useMessagesEventBus()
  const isEnabled = enabled !== false && !!convoId

  useEffect(() => {
    if (!isEnabled || !convoId) return

    return messagesBus.on(
      event => {
        if (event.type === 'gap') {
          void queryClient.invalidateQueries({
            queryKey: createListJoinRequestsQueryKey({convoId}),
          })
          return
        }
        if (event.type !== 'logs') return
        for (const log of event.logs) {
          if (
            bsky.isType(chatBskyConvoDefsLogIncomingJoinRequest, log) ||
            bsky.isType(chatBskyConvoDefsLogApproveJoinRequest, log) ||
            bsky.isType(chatBskyConvoDefsLogRejectJoinRequest, log)
          ) {
            void queryClient.invalidateQueries({
              queryKey: createListJoinRequestsQueryKey({convoId}),
            })
            return
          }
        }
      },
      {convoId},
    )
  }, [isEnabled, convoId, messagesBus, queryClient])

  return useInfiniteQuery({
    enabled: isEnabled,
    queryKey: createListJoinRequestsQueryKey({convoId: convoId ?? ''}),
    queryFn: async ({pageParam}) => {
      return await client.call(chatBskyGroupListJoinRequests, {
        // guarded by `isEnabled`
        convoId: convoId!,
        cursor: pageParam,
        limit: JOIN_REQUESTS_THRESHOLD,
      })
    },
    initialPageParam: undefined as string | undefined,
    getNextPageParam: page => page.cursor,
    staleTime: STALE.MINUTES.ONE,
  })
}
