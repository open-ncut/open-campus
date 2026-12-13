import {hasSyncedLabel, SYNCED_LABEL} from '#/features/shared/externalMirror'
import {app} from '#/lexicons'
import * as bsky from '#/types/bsky'
import {type ContentFilterPref} from './queries'

export {hasSyncedLabel, SYNCED_LABEL}

export function getSyncedFilterFetchLimit(
  baseLimit: number,
  pref: ContentFilterPref | undefined,
  overfetchLimit = baseLimit * 2,
): number {
  return pref?.hideUnfollowedSynced ? overfetchLimit : baseLimit
}

export function shouldHideSyncedPost(
  post: app.bsky.feed.defs.PostView,
  pref: ContentFilterPref | undefined,
): boolean {
  if (!pref?.hideUnfollowedSynced) {
    return false
  }
  if (!hasSyncedLabel(post)) {
    return false
  }
  return !post.author.viewer?.following
}

export function isRepostedByFollowedUser(
  feedItem: app.bsky.feed.defs.FeedViewPost,
): boolean {
  return (
    bsky.isType(app.bsky.feed.defs.reasonRepost, feedItem.reason) &&
    Boolean(feedItem.reason.by.viewer?.following)
  )
}

export function shouldHideFeedItem(
  item: app.bsky.feed.defs.FeedViewPost,
  pref: ContentFilterPref | undefined,
): boolean {
  if (isRepostedByFollowedUser(item)) {
    return false
  }
  return shouldHideSyncedPost(item.post, pref)
}
