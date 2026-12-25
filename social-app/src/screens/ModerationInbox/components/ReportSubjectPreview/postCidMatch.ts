import {getBlobCidString} from '@atproto/lex'

import {type app} from '#/lexicons'
import {main as appBskyEmbedExternal} from '#/lexicons/app/bsky/embed/external'
import {
  image as appBskyEmbedGalleryImage,
  main as appBskyEmbedGallery,
} from '#/lexicons/app/bsky/embed/gallery'
import {main as appBskyEmbedImages} from '#/lexicons/app/bsky/embed/images'
import {
  main as appBskyEmbedRecordWithMedia,
} from '#/lexicons/app/bsky/embed/recordWithMedia'
import {main as appBskyEmbedVideo} from '#/lexicons/app/bsky/embed/video'
import {main as appBskyFeedPost} from '#/lexicons/app/bsky/feed/post'
import * as bsky from '#/types/bsky'

/** Match a post's record CID or a blob directly embedded in that post. */
export function postCidMatch(
  post: Pick<app.bsky.feed.defs.PostView, 'cid' | 'record'>,
  subjectCid: string,
): 'record' | 'embed' | undefined {
  if (post.cid === subjectCid) return 'record'
  if (!bsky.matches(appBskyFeedPost, post.record, {strict: false})) return

  const embed = bsky.isType(
    appBskyEmbedRecordWithMedia,
    post.record.embed,
  )
    ? post.record.embed.media
    : post.record.embed

  if (bsky.isType(appBskyEmbedImages, embed)) {
    if (
      embed.images.some(({image}) => getBlobCidString(image) === subjectCid)
    ) {
      return 'embed'
    }
  } else if (bsky.isType(appBskyEmbedVideo, embed)) {
    if (
      getBlobCidString(embed.video) === subjectCid ||
      embed.captions?.some(({file}) => getBlobCidString(file) === subjectCid)
    ) {
      return 'embed'
    }
  } else if (bsky.isType(appBskyEmbedGallery, embed)) {
    if (
      embed.items.some(
        item =>
          bsky.isType(appBskyEmbedGalleryImage, item) &&
          getBlobCidString(item.image) === subjectCid,
      )
    ) {
      return 'embed'
    }
  } else if (bsky.isType(appBskyEmbedExternal, embed)) {
    if (getBlobCidString(embed.external.thumb) === subjectCid) return 'embed'
  }
}
