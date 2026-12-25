import {type FeedPostSlice, type FeedPostSliceItem} from '#/state/queries/post-feed'

/**
 * The feed rows that can carry feedback for one or more posts. Kept
 * structural so this module does not need to import the feed list.
 */
type FeedbackRow =
  | {
      type: 'sliceItem'
      slice: Pick<FeedPostSlice, 'items' | 'feedContext' | 'reqId'>
    }
  | {
      type: 'videoGridRow'
      items: FeedPostSliceItem[]
      feedContexts: (string | undefined)[]
      reqIds: (string | undefined)[]
    }

function isFeedbackRow(feedRow: {type: string}): feedRow is FeedbackRow {
  return feedRow.type === 'sliceItem' || feedRow.type === 'videoGridRow'
}

/**
 * The posts and their feed attribution contained in a feed row. Rows that do
 * not contain posts, such as interstitials, return an empty list.
 */
export function getItemsForFeedback(feedRow: {type: string}): {
  item: FeedPostSliceItem
  feedContext: string | undefined
  reqId: string | undefined
}[] {
  if (!isFeedbackRow(feedRow)) return []

  if (feedRow.type === 'sliceItem') {
    return feedRow.slice.items.map(item => ({
      item,
      feedContext: feedRow.slice.feedContext,
      reqId: feedRow.slice.reqId,
    }))
  }

  return feedRow.items.map((item, i) => ({
    item,
    feedContext: feedRow.feedContexts[i],
    reqId: feedRow.reqIds[i],
  }))
}
