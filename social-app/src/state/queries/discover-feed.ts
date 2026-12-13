import {
  type FetchNextPageOptions,
  type InfiniteData,
  type QueryClient,
  type QueryKey,
} from '@tanstack/react-query'

import {DISCOVER_FEED_URI} from '#/lib/constants'
import {getErrorName} from '#/lib/xrpc-error'
import {IS_WEB, OPEN_CAMPUS_CLOSED} from '#/env'

type DiscoverPage = {cursor?: string; discoverRefresh?: true}
type DiscoverData = InfiniteData<DiscoverPage, {cursor?: string} | undefined>

export function isCampusDiscoverFeed(feedOrDesc?: string): boolean {
  if (!OPEN_CAMPUS_CLOSED || !feedOrDesc) {
    return false
  }
  return (
    feedOrDesc === DISCOVER_FEED_URI ||
    feedOrDesc === `feedgen|${DISCOVER_FEED_URI}`
  )
}

export function isDiscoverCursorExpired(
  error: unknown,
  isCampusDiscover = true,
): boolean {
  return isCampusDiscover && getErrorName(error) === 'InvalidDiscoverCursor'
}

export function shouldShowCampusDiscoverRefresh({
  isScrolledDown,
  hasNew,
}: {
  isScrolledDown: boolean
  hasNew: boolean
}): boolean {
  return IS_WEB || isScrolledDown || hasNew
}

export function hasDiscoverContinuation(data: DiscoverData | undefined) {
  const cursor = data?.pages.at(-1)?.cursor ?? data?.pageParams.at(-1)?.cursor
  return cursor?.startsWith('discover-v1|') ?? false
}

export function orderDiscoverPages<T extends DiscoverPage>(pages: T[]) {
  const refreshed = pages.filter(page => page.discoverRefresh)
  return refreshed.length
    ? [...refreshed.reverse(), ...pages.filter(page => !page.discoverRefresh)]
    : pages
}

type DiscoverAdvance = 'loaded' | 'empty' | 'failed' | 'busy' | undefined

/**
 * Pull-to-refresh shares the regular fetchNextPage with scrolling. Keep the
 * cached pages and params in delivery order and promote only the rendered page.
 * An empty last page stops scrolling until a refresh retries its cursor.
 */
export async function advanceDiscoverFeed(
  queryClient: QueryClient,
  queryKey: QueryKey,
  fetchNextPage: (options: FetchNextPageOptions) => Promise<{
    data: DiscoverData | undefined
    error: Error | null
  }>,
): Promise<DiscoverAdvance> {
  const state = queryClient.getQueryState<DiscoverData>(queryKey)
  const data = state?.data
  if (!state || !data || !hasDiscoverContinuation(data)) return

  if (isDiscoverCursorExpired(state.error)) return
  if (state.fetchStatus !== 'idle' && !state.fetchMeta?.fetchMore) return 'busy'

  if (!data.pages.at(-1)?.cursor) {
    queryClient.setQueryData<DiscoverData>(queryKey, {
      pages: data.pages.slice(0, -1),
      pageParams: data.pageParams.slice(0, -1),
    })
  }

  const {data: result, error} = await fetchNextPage({cancelRefetch: false})
  if (isDiscoverCursorExpired(error)) return
  if (error) return 'failed'

  const cursor = result?.pages.at(-1)?.cursor
  if (!cursor) return 'empty'

  queryClient.setQueryData<DiscoverData>(queryKey, current => {
    if (!current) return current
    return {
      ...current,
      pages: current.pages.map(page =>
        page.cursor === cursor ? {...page, discoverRefresh: true} : page,
      ),
    }
  })
  return 'loaded'
}
