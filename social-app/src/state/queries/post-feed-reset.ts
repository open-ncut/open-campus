import {type QueryClient} from '@tanstack/react-query'

/** Shared root for post-feed query keys; kept lightweight for non-feed callers. */
export const POST_FEED_RQKEY_ROOT = 'post-feed'

export function resetPostsFeedQueries(queryClient: QueryClient, timeout = 0) {
  setTimeout(() => {
    void queryClient.resetQueries({
      predicate: query => query.queryKey[0] === POST_FEED_RQKEY_ROOT,
    })
  }, timeout)
}

export function resetProfilePostsQueries(
  queryClient: QueryClient,
  did: string,
  timeout = 0,
) {
  setTimeout(() => {
    void queryClient.resetQueries({
      predicate: query =>
        !!(
          query.queryKey[0] === POST_FEED_RQKEY_ROOT &&
          (query.queryKey[1] as string)?.includes(did)
        ),
    })
  }, timeout)
}
