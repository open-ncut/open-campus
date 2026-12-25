import {describe, expect, it} from '@jest/globals'

import {OPEN_CAMPUS_LABELER_DID} from '#/lib/constants'
import {
  getSyncedFilterFetchLimit,
  hasSyncedLabel,
  isRepostedByFollowedUser,
  shouldHideFeedItem,
  shouldHideSyncedPost,
  SYNCED_LABEL,
} from '#/features/contentFilters/filters'
import {type ContentFilterPref} from '#/features/contentFilters/queries'
import {type app, type com} from '#/lexicons'

const HIDE_PREF: ContentFilterPref = {hideUnfollowedSynced: true}
const SHOW_PREF: ContentFilterPref = {hideUnfollowedSynced: false}

function makeLabel(
  val: string,
  src: string = OPEN_CAMPUS_LABELER_DID,
): com.atproto.label.defs.Label {
  return {
    src,
    uri: 'at://did:plc:author/app.bsky.feed.post/1',
    val,
    cts: '2026-12-03T00:00:00.000Z',
  }
}

function makePost({
  synced = false,
  following = false,
}: {
  synced?: boolean
  following?: boolean
} = {}): app.bsky.feed.defs.PostView {
  return {
    $type: 'app.bsky.feed.defs#postView',
    uri: 'at://did:plc:author/app.bsky.feed.post/1',
    cid: 'bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm',
    author: {
      did: 'did:plc:author',
      handle: 'author.test',
      viewer: following
        ? {following: 'at://did:plc:viewer/app.bsky.graph.follow/1'}
        : {},
    },
    record: {
      $type: 'app.bsky.feed.post',
      text: 'hello',
      createdAt: '2026-12-03T00:00:00.000Z',
    },
    indexedAt: '2026-12-03T00:00:00.000Z',
    labels: synced ? [makeLabel(SYNCED_LABEL)] : [],
  }
}

function makeRepostItem({
  post,
  reposterFollowing,
}: {
  post: app.bsky.feed.defs.PostView
  reposterFollowing: boolean
}): app.bsky.feed.defs.FeedViewPost {
  return {
    post,
    reason: {
      $type: 'app.bsky.feed.defs#reasonRepost',
      by: {
        did: 'did:plc:reposter',
        handle: 'reposter.test',
        viewer: reposterFollowing
          ? {following: 'at://did:plc:viewer/app.bsky.graph.follow/2'}
          : {},
      },
      indexedAt: '2026-12-03T00:01:00.000Z',
    },
  }
}

describe('content-filters', () => {
  describe('hasSyncedLabel', () => {
    it('detects the synced label on a post', () => {
      expect(hasSyncedLabel(makePost({synced: true}))).toBe(true)
      expect(hasSyncedLabel(makePost({synced: false}))).toBe(false)
    })

    it('ignores synced labels from untrusted sources', () => {
      const selfLabeled = {
        ...makePost({synced: false, following: false}),
        labels: [makeLabel(SYNCED_LABEL, 'did:plc:author')],
      }
      const thirdPartyLabeled = {
        ...makePost({synced: false, following: false}),
        labels: [makeLabel(SYNCED_LABEL, 'did:plc:other-labeler')],
      }

      expect(hasSyncedLabel(selfLabeled)).toBe(false)
      expect(shouldHideSyncedPost(selfLabeled, HIDE_PREF)).toBe(false)
      expect(hasSyncedLabel(thirdPartyLabeled)).toBe(false)
      expect(shouldHideSyncedPost(thirdPartyLabeled, HIDE_PREF)).toBe(false)
    })
  })

  describe('shouldHideSyncedPost', () => {
    it('never hides a local post', () => {
      const localUnfollowed = makePost({synced: false, following: false})
      const localFollowed = makePost({synced: false, following: true})

      expect(shouldHideSyncedPost(localUnfollowed, HIDE_PREF)).toBe(false)
      expect(shouldHideSyncedPost(localFollowed, HIDE_PREF)).toBe(false)
    })

    it('hides a synced post by an unfollowed author when pref is true', () => {
      const post = makePost({synced: true, following: false})

      expect(shouldHideSyncedPost(post, HIDE_PREF)).toBe(true)
    })

    it('does not hide a synced post by a followed author', () => {
      const post = makePost({synced: true, following: true})

      expect(shouldHideSyncedPost(post, HIDE_PREF)).toBe(false)
    })

    it('does not hide when pref is false or undefined', () => {
      const post = makePost({synced: true, following: false})

      expect(shouldHideSyncedPost(post, SHOW_PREF)).toBe(false)
      expect(shouldHideSyncedPost(post, undefined)).toBe(false)
    })
  })

  describe('isRepostedByFollowedUser / shouldHideFeedItem', () => {
    it('does not hide a feed item reposted by a followed user', () => {
      const syncedUnfollowed = makePost({synced: true, following: false})
      const item = makeRepostItem({
        post: syncedUnfollowed,
        reposterFollowing: true,
      })

      expect(isRepostedByFollowedUser(item)).toBe(true)
      expect(shouldHideFeedItem(item, HIDE_PREF)).toBe(false)
    })

    it('hides a feed item reposted by an unfollowed user', () => {
      const syncedUnfollowed = makePost({synced: true, following: false})
      const item = makeRepostItem({
        post: syncedUnfollowed,
        reposterFollowing: false,
      })

      expect(isRepostedByFollowedUser(item)).toBe(false)
      expect(shouldHideFeedItem(item, HIDE_PREF)).toBe(true)
    })
  })

  describe('getSyncedFilterFetchLimit', () => {
    it('overfetches only when hideUnfollowedSynced is true', () => {
      expect(getSyncedFilterFetchLimit(30, undefined)).toBe(30)
      expect(getSyncedFilterFetchLimit(30, SHOW_PREF)).toBe(30)
      expect(getSyncedFilterFetchLimit(30, HIDE_PREF)).toBe(60)
      expect(getSyncedFilterFetchLimit(25, HIDE_PREF, 40)).toBe(40)
    })
  })
})
