import {useCallback} from 'react'
import {useQueryClient} from '@tanstack/react-query'

import {useChatClient} from '#/state/session'

export function usePrefetchJoinLinkPreviews() {
  const client = useChatClient()
  const queryClient = useQueryClient()

  return useCallback(
    async (args: {codes: string[]; hasSession: boolean}): Promise<void> => {
      const {prefetchJoinLinkPreviews} = await import(
        '#/state/queries/join-links'
      )
      return prefetchJoinLinkPreviews(queryClient, client, args)
    },
    [client, queryClient],
  )
}
