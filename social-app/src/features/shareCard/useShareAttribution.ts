import {useEffect, useRef} from 'react'

import {useCampusXrpc} from '#/lib/campus-xrpc'
import {useSession} from '#/state/session'
import {trackPostView, trackScan} from './api'
import {
  setShareCardId,
  shouldTrackPostView,
  shouldTrackShareScan,
} from './attribution'
import {isValidShareCardId} from './attribution-utils'

/**
 * Best-effort attribution for a post thread.
 *
 * Storing the card ID must survive until signup, while scans and views are
 * deduped per UTC day on the client and again by the server. Tracking never
 * blocks rendering and failures are swallowed by the API layer.
 */
export function useShareAttribution({
  postUri,
  share,
}: {
  postUri: string
  share?: string
}) {
  const {client} = useCampusXrpc()
  const {currentAccount} = useSession()
  const runKey = `${postUri}\n${share ?? ''}`
  const lastRunRef = useRef<string | null>(null)

  useEffect(() => {
    if (lastRunRef.current === runKey) return
    lastRunRef.current = runKey

    const options = {
      client,
      serviceUrl: currentAccount?.service,
    }
    const cardId = share && isValidShareCardId(share) ? share : undefined
    if (cardId) {
      setShareCardId(cardId)
      if (shouldTrackShareScan(cardId)) {
        void trackScan(cardId, options)
      }
    }

    if (shouldTrackPostView(postUri)) {
      void trackPostView(postUri, options)
    }
  }, [client, currentAccount?.service, postUri, share, runKey])
}
