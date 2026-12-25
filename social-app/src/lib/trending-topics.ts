import {makeRecordUri} from '#/lib/strings/url-helpers'
import {type app} from '#/lexicons'

export function getTrendingTopicFeedUri(
  topic: Pick<app.bsky.unspecced.defs.TrendView, 'link'>,
): string | undefined {
  const match = topic.link.match(/^\/profile\/([^/]+)\/feed\/([^/?#]+)/)
  if (!match) return undefined
  return makeRecordUri(
    decodeURIComponent(match[1]),
    'app.bsky.feed.generator',
    decodeURIComponent(match[2]),
  )
}
