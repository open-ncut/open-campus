import {type PropsWithChildren} from 'react'

import {type LiveEventsWorkerResponse} from '#/features/liveEvents/types'

export const DEFAULT_LIVE_EVENTS: LiveEventsWorkerResponse = {
  feeds: [],
}

const EMPTY_SET = new Set<string>()

export function Provider({children}: PropsWithChildren<{}>) {
  return <>{children}</>
}

export async function prefetchLiveEvents() {}

export function useLiveEvents(): LiveEventsWorkerResponse {
  return DEFAULT_LIVE_EVENTS
}

export function useUserPreferencedLiveEvents(): LiveEventsWorkerResponse {
  return DEFAULT_LIVE_EVENTS
}

export function useActiveLiveEventFeedUris(): Set<string> {
  return EMPTY_SET
}
