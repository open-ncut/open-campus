import {
  type Client,
  type XrpcRequestParams,
  XrpcResponseError,
} from '@atproto/lex'

import {PUBLIC_APPVIEW} from '#/lib/constants'
import {createLexClient} from '#/lib/lexClient'
import {
  getAppLanguageAsContentLanguage,
  getContentLanguages,
} from '#/state/preferences/languages'
import {isCampusDiscoverFeed} from '#/state/queries/discover-feed'
import {type app} from '#/lexicons'
import {main as appBskyFeedGetFeed} from '#/lexicons/app/bsky/feed/getFeed'
import {type FeedAPI, type FeedAPIResponse} from './types'
import {
  createBskyFeedHeaders,
  createBskyTopicsHeader,
  isBlueskyOwnedFeed,
} from './utils'

type GetCustomFeedParams = XrpcRequestParams<typeof app.bsky.feed.getFeed.main>

export class CustomFeedAPI implements FeedAPI {
  client: Client
  params: GetCustomFeedParams
  userInterests?: string
  includeDeviceSessionHeaders: boolean

  constructor({
    client,
    feedParams,
    userInterests,
    includeDeviceSessionHeaders = true,
  }: {
    client: Client
    feedParams: GetCustomFeedParams
    userInterests?: string
    includeDeviceSessionHeaders?: boolean
  }) {
    this.client = client
    this.params = feedParams
    this.userInterests = userInterests
    this.includeDeviceSessionHeaders = includeDeviceSessionHeaders
  }

  async peekLatest(): Promise<app.bsky.feed.defs.FeedViewPost> {
    const contentLangs = getContentLanguages().join(',')
    const data = await this.client.call(
      appBskyFeedGetFeed,
      {
        ...this.params,
        limit: 1,
      },
      {
        headers: {
          ...createBskyFeedHeaders(this.params.feed),
          'Accept-Language': contentLangs,
        },
      },
    )
    return data.feed[0]
  }

  async fetch({
    cursor,
    limit,
    signal,
  }: {
    cursor: string | undefined
    limit: number
    signal?: AbortSignal
  }): Promise<FeedAPIResponse> {
    const contentLangs = getContentLanguages().join(',')
    const isBlueskyOwned = isBlueskyOwnedFeed(this.params.feed)
    const isCampusDiscover = isCampusDiscoverFeed(this.params.feed)

    /*
     * Campus Discover also uses the appview client for guests. An empty page
     * marks the end of this feed, so response errors must reach the query.
     */
    const data =
      this.client.did || isCampusDiscover
        ? await this.client.call(
            appBskyFeedGetFeed,
            {
              ...this.params,
              cursor,
              limit,
            },
            {
              signal,
              headers: {
                ...createBskyFeedHeaders(this.params.feed),
                ...(isBlueskyOwned
                  ? createBskyTopicsHeader(this.userInterests)
                  : {}),
                'Accept-Language': contentLangs,
              },
            },
          )
        : await loggedOutFetch(
            {...this.params, cursor, limit},
            this.includeDeviceSessionHeaders,
            signal,
          )

    if (!data) {
      return {
        feed: [],
      }
    }

    // NOTE
    // some custom feeds fail to enforce the pagination limit
    // so we manually truncate here
    // -prf
    const feed =
      data.feed.length > limit ? data.feed.slice(0, limit) : data.feed
    return {
      cursor: data.cursor,
      feed,
    }
  }
}

let loggedOutAppviewClientWithDeviceHeaders: Client | undefined
let loggedOutAppviewClientWithoutDeviceHeaders: Client | undefined

/**
 * The unauthenticated {@link Client} for logged-out feed reads, pointed at the
 * direct appview ({@link PUBLIC_APPVIEW}, `api.bsky.app`).
 */
function getLoggedOutAppviewClient(
  includeDeviceSessionHeaders: boolean,
): Client {
  if (includeDeviceSessionHeaders) {
    return (loggedOutAppviewClientWithDeviceHeaders ??= createLexClient(
      {service: PUBLIC_APPVIEW},
      {includeDeviceSessionHeaders: true},
    ))
  }
  return (loggedOutAppviewClientWithoutDeviceHeaders ??= createLexClient(
    {service: PUBLIC_APPVIEW},
    {includeDeviceSessionHeaders: false},
  ))
}

async function loggedOutFetch(
  params: GetCustomFeedParams,
  includeDeviceSessionHeaders: boolean,
  signal?: AbortSignal,
): Promise<app.bsky.feed.getFeed.$OutputBody | null> {
  const contentLangs = getAppLanguageAsContentLanguage()

  let data = await getFeedOrNull(
    params,
    contentLangs,
    includeDeviceSessionHeaders,
    signal,
  )
  if (data?.feed?.length) {
    return data
  }

  // no data, try again with language headers removed
  data = await getFeedOrNull(params, '', includeDeviceSessionHeaders, signal)
  return data
}

async function getFeedOrNull(
  params: GetCustomFeedParams,
  contentLangs: string,
  includeDeviceSessionHeaders: boolean,
  signal?: AbortSignal,
): Promise<app.bsky.feed.getFeed.$OutputBody | null> {
  try {
    return await getLoggedOutAppviewClient(includeDeviceSessionHeaders).call(
      appBskyFeedGetFeed,
      params,
      {
        signal,
        headers: {
          ...createBskyFeedHeaders(params.feed),
          'Accept-Language': contentLangs,
        },
      },
    )
  } catch (e) {
    if (e instanceof XrpcResponseError) {
      return null
    }
    throw e
  }
}
