import {AtUri} from '@atproto/syntax'

import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {makeProfileLink} from '#/lib/routes/links'
import {toShareUrl} from '#/lib/strings/url-helpers'
import {getPostSourcePlatform} from '#/features/shared/externalMirror'
import {app} from '#/lexicons'
import * as bsky from '#/types/bsky'

export const SHARE_CARD_WIDTH = 600

/**
 * Maximum card height in logical px. Content past this point is clipped above
 * the QR footer and faded into it, so the exported PNG stays share-friendly and
 * the conversion target is always visible.
 */
export const SHARE_CARD_MAX_HEIGHT = 1800

/**
 * Height available to the body once the outer padding and the QR footer block
 * are reserved. `footerHeight` is the measured footer, excluding its top
 * margin, so the footer itself is never squeezed by the cap.
 */
export function getShareCardContentMaxHeight({
  cardPadding,
  footerHeight,
  footerMarginTop,
  reservedHeight = 0,
}: {
  cardPadding: number
  footerHeight: number
  footerMarginTop: number
  /** Fixed chrome above the body, such as a window header bar. */
  reservedHeight?: number
}): number {
  return Math.max(
    0,
    SHARE_CARD_MAX_HEIGHT -
      cardPadding * 2 -
      footerHeight -
      footerMarginTop -
      reservedHeight,
  )
}

/**
 * A local image referenced by a post embed. URLs are already resolved to the
 * local blob host so the card never loads remote images from an unknown host.
 */
export type ShareCardImage = {
  url: string
  alt: string
  aspectRatio?: number
}

export type ShareCardSource = 'Open Campus' | 'Dora Campus' | 'Campus Meow'

/**
 * Returns the post record when it has the expected shape. `PostView.record`
 * is a loose lex map, so a full match keeps the card from reading properties
 * that are not on a post.
 */
export function getPostRecord(
  post: app.bsky.feed.defs.PostView,
): app.bsky.feed.post.Main | undefined {
  return bsky.matches(app.bsky.feed.post, post.record) ? post.record : undefined
}

export function getPostText(post: app.bsky.feed.defs.PostView): string {
  const text = getPostRecord(post)?.text ?? ''
  return text.replace(/\s+/g, ' ').trim()
}

export function getPostCreatedAt(post: app.bsky.feed.defs.PostView): string {
  return getPostRecord(post)?.createdAt ?? post.indexedAt
}

export function getPostRkey(post: app.bsky.feed.defs.PostView): string {
  try {
    return new AtUri(post.uri).rkey
  } catch {
    return ''
  }
}

/**
 * Public post URL used by the QR code. The tracking parameter is first-party
 * and intentionally fixed for the MVP spike.
 */
export function getPostShareUrl(post: app.bsky.feed.defs.PostView): string {
  const rkey = getPostRkey(post)
  if (!rkey) return ''
  return `${toShareUrl(makeProfileLink(post.author, 'post', rkey))}?share=demo`
}

/**
 * Images from a normal image embed, a gallery embed, or the media half of a
 * record-with-media embed. Other embed types have no card image.
 */
export function getPostImages(
  post: app.bsky.feed.defs.PostView,
): ShareCardImage[] {
  const embed = post.embed
  if (!embed) return []

  if (bsky.isType(app.bsky.embed.images.view, embed)) {
    return imagesToCardImages(embed.images)
  }
  if (bsky.isType(app.bsky.embed.gallery.view, embed)) {
    return galleryToCardImages(embed.items)
  }
  if (bsky.isType(app.bsky.embed.recordWithMedia.view, embed)) {
    const media = embed.media
    if (bsky.isType(app.bsky.embed.images.view, media)) {
      return imagesToCardImages(media.images)
    }
    if (bsky.isType(app.bsky.embed.gallery.view, media)) {
      return galleryToCardImages(media.items)
    }
  }
  return []
}

/**
 * Local poster URL for a video embed, including the media half of a
 * record-with-media embed. The share card renders this poster instead of
 * mounting a video surface during capture.
 */
export function getPostVideoThumbnail(
  post: app.bsky.feed.defs.PostView,
): string | undefined {
  const embed = post.embed
  if (!embed) return undefined

  if (bsky.isType(app.bsky.embed.video.view, embed)) {
    return resolveLocalAssetUrl(embed.thumbnail)
  }
  if (
    bsky.isType(app.bsky.embed.recordWithMedia.view, embed) &&
    bsky.isType(app.bsky.embed.video.view, embed.media)
  ) {
    return resolveLocalAssetUrl(embed.media.thumbnail)
  }
  return undefined
}

/**
 * Local URLs for media that the share card must load before capture. The
 * dialog prefetches these and ShareCard waits briefly for them; embeds without
 * media (text, link cards, polls) are ready immediately.
 */
export function getPostEmbedMediaUrls(
  post: app.bsky.feed.defs.PostView,
): string[] {
  const images = getPostImages(post).map(image => image.url)
  const thumbnail = getPostVideoThumbnail(post)
  return thumbnail ? [thumbnail, ...images] : images
}

/**
 * Author avatar plus every embed media URL the card renders. Used by the dialog
 * prefetch and by the card's readiness check.
 */
export function getPostMediaUrls(post: app.bsky.feed.defs.PostView): string[] {
  const avatar = resolveLocalAssetUrl(post.author.avatar)
  const media = getPostEmbedMediaUrls(post)
  return avatar ? [avatar, ...media] : media
}

function imagesToCardImages(
  images: app.bsky.embed.images.ViewImage[],
): ShareCardImage[] {
  const result: ShareCardImage[] = []
  for (const image of images) {
    const url =
      resolveLocalAssetUrl(image.thumb) ?? resolveLocalAssetUrl(image.fullsize)
    if (!url) continue
    result.push({
      url,
      alt: image.alt,
      aspectRatio: image.aspectRatio
        ? image.aspectRatio.width / image.aspectRatio.height
        : undefined,
    })
  }
  return result
}

function galleryToCardImages(
  items: app.bsky.embed.gallery.View['items'],
): ShareCardImage[] {
  const result: ShareCardImage[] = []
  for (const item of items) {
    if (!bsky.isType(app.bsky.embed.gallery.viewImage, item)) continue
    const url =
      resolveLocalAssetUrl(item.thumbnail) ??
      resolveLocalAssetUrl(item.fullsize)
    if (!url) continue
    result.push({
      url,
      alt: item.alt,
      aspectRatio: item.aspectRatio
        ? item.aspectRatio.width / item.aspectRatio.height
        : undefined,
    })
  }
  return result
}

/**
 * Local posts are Open Campus. Posts imported from a legacy campus wall keep
 * their source platform label, mirroring the profile badge logic.
 */
export function getPostSourceLabel(
  post: app.bsky.feed.defs.PostView,
): ShareCardSource {
  const platform = getPostSourcePlatform(post)
  if (platform === 'dlxy') return 'Dora Campus'
  if (platform === 'xym') return 'Campus Meow'
  return 'Open Campus'
}
