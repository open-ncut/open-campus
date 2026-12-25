import {useEffect} from 'react'
import {useQueryClient} from '@tanstack/react-query'

import {useMessagesEventBus} from '#/state/messages/events'
import {RQKEY_PARTIAL as UNREAD_COUNTS_RQKEY_PARTIAL} from '#/state/queries/messages/get-unread-counts'

/**
 * Keeps the unread badge query fresh without pulling the full convo-list cache
 * synchronization (and chat lexicons) into the root shell bundle.
 */
export function UnreadCountsSync() {
  const messagesBus = useMessagesEventBus()
  const queryClient = useQueryClient()

  useEffect(() => {
    let pending: ReturnType<typeof setTimeout> | undefined
    const scheduleInvalidate = () => {
      if (pending) return
      pending = setTimeout(() => {
        pending = undefined
        void queryClient.invalidateQueries({
          queryKey: UNREAD_COUNTS_RQKEY_PARTIAL,
        })
      }, 500)
    }
    const unsubscribe = messagesBus.on(
      events => {
        if (events.type === 'gap' || events.type === 'logs') {
          scheduleInvalidate()
        }
      },
      {convoId: undefined},
    )
    return () => {
      unsubscribe()
      if (pending) clearTimeout(pending)
    }
  }, [messagesBus, queryClient])

  return null
}
