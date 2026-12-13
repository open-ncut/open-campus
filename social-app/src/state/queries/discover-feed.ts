import {
  type FetchNextPageOptions,
  type InfiniteData,
  type QueryClient,
  type QueryKey,
} from '@tanstack/react-query'

import {getErrorName} from '#/lib/xrpc-error'

type DiscoverPage = {cursor?: string; discoverRefresh?: true}
type DiscoverData = InfiniteData<DiscoverPage, {cursor?: string} | undefined>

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

  if (getErrorName(state.error) === 'InvalidDiscoverCursor') return
  if (state.fetchStatus !== 'idle' && !state.fetchMeta?.fetchMore) return 'busy'

  if (!data.pages.at(-1)?.cursor) {
    queryClient.setQueryData<DiscoverData>(queryKey, {
      pages: data.pages.slice(0, -1),
      pageParams: data.pageParams.slice(0, -1),
    })
  }

  const {data: result, error} = await fetchNextPage({cancelRefetch: false})
  if (getErrorName(error) === 'InvalidDiscoverCursor') return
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
