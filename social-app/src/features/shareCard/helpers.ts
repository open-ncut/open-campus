import {AtUri} from '@atproto/syntax'
import {type Theme, utils as alfUtils} from '@bsky.app/alf'

import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {makeProfileLink} from '#/lib/routes/links'
import {toShareUrl} from '#/lib/strings/url-helpers'
import {type app} from '#/lexicons'
import {
  view as appBskyEmbedGalleryView,
  viewImage as appBskyEmbedGalleryViewImage,
} from '#/lexicons/app/bsky/embed/gallery'
import {view as appBskyEmbedImagesView} from '#/lexicons/app/bsky/embed/images'
import {
  view as appBskyEmbedRecordWithMediaView,
} from '#/lexicons/app/bsky/embed/recordWithMedia'
import {view as appBskyEmbedVideoView} from '#/lexicons/app/bsky/embed/video'
import {main as appBskyFeedPost} from '#/lexicons/app/bsky/feed/post'
import {
  view as socialOpencampusEmbedPollView,
} from '#/lexicons/social/opencampus/embed/poll'
import * as bsky from '#/types/bsky'

export type ShareCardPalette = {
  cardBg: string
  actionbarBg: string
  ink: string
  muted: string
  softBg: string
  softBorder: string
  windowBorder: string
  fadeStart: string
  qrInk: string
  brandAccent: string
}

/**
 * Derives share-card surfaces and ink directly from the active ALF theme
 * (including `light`, `dim`, or `dark` and the user's chosen `accent` scale).
 */
export function getShareCardPalette(theme: Theme): ShareCardPalette {
  const cardBg = theme.atoms.bg.backgroundColor
  return {
    cardBg,
    actionbarBg: theme.atoms.bg_contrast_25.backgroundColor,
    ink: theme.atoms.text.color,
    muted: theme.atoms.text_contrast_medium.color,
    softBg: theme.atoms.bg_contrast_25.backgroundColor,
    softBorder: theme.atoms.border_contrast_low.borderColor,
    windowBorder:
      theme.scheme === 'light'
        ? theme.atoms.border_contrast_medium.borderColor
        : theme.atoms.border_contrast_low.borderColor,
    fadeStart: alfUtils.alpha(cardBg, 0),
    qrInk: theme.atoms.text.color,
    brandAccent: theme.palette.primary_500,
  }
}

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
}: {
  cardPadding: number
  footerHeight: number
  footerMarginTop: number
}): number {
  return Math.max(
    0,
    SHARE_CARD_MAX_HEIGHT - cardPadding * 2 - footerHeight - footerMarginTop,
  )
}

/**
 * A local image referenced by a post embed. URLs are already resolved to the
 * local blob host so the card never loads remote images from an unknown host.
 */
type ShareCardImage = {
  url: string
  alt: string
  aspectRatio?: number
}

/**
 * Returns the post record when it has the expected shape. `PostView.record`
 * is a loose lex map, so a full match keeps the card from reading properties
 * that are not on a post.
 */
export function getPostRecord(
  post: app.bsky.feed.defs.PostView,
): app.bsky.feed.post.Main | undefined {
  return bsky.matches(appBskyFeedPost, post.record) ? post.record : undefined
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

  if (bsky.isType(appBskyEmbedImagesView, embed)) {
    return imagesToCardImages(embed.images)
  }
  if (bsky.isType(appBskyEmbedGalleryView, embed)) {
    return galleryToCardImages(embed.items)
  }
  if (bsky.isType(appBskyEmbedRecordWithMediaView, embed)) {
    const media = embed.media
    if (bsky.isType(appBskyEmbedImagesView, media)) {
      return imagesToCardImages(media.images)
    }
    if (bsky.isType(appBskyEmbedGalleryView, media)) {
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
function getPostVideoThumbnail(
  post: app.bsky.feed.defs.PostView,
): string | undefined {
  const embed = post.embed
  if (!embed) return undefined

  if (bsky.isType(appBskyEmbedVideoView, embed)) {
    return resolveLocalAssetUrl(embed.thumbnail)
  }
  if (
    bsky.isType(appBskyEmbedRecordWithMediaView, embed) &&
    bsky.isType(appBskyEmbedVideoView, embed.media)
  ) {
    return resolveLocalAssetUrl(embed.media.thumbnail)
  }
  return undefined
}

/**
 * Local thumbnails attached to poll options so image-poll share cards wait
 * for option media before capture.
 */
function getPostPollThumbnails(
  post: app.bsky.feed.defs.PostView,
): string[] {
  const embed = post.embed
  if (!embed || !bsky.isType(socialOpencampusEmbedPollView, embed)) {
    return []
  }
  const urls: string[] = []
  for (const option of embed.options) {
    const url =
      resolveLocalAssetUrl(option.image?.thumb) ??
      resolveLocalAssetUrl(option.image?.fullsize)
    if (url) urls.push(url)
  }
  return urls
}

/**
 * Local URLs for media that the share card must load before capture. The
 * dialog prefetches these and ShareCard waits briefly for them; embeds without
 * media (text, link cards, text-only polls) are ready immediately.
 */
function getPostEmbedMediaUrls(
  post: app.bsky.feed.defs.PostView,
): string[] {
  const images = getPostImages(post).map(image => image.url)
  const pollThumbs = getPostPollThumbnails(post)
  const thumbnail = getPostVideoThumbnail(post)
  return thumbnail
    ? [thumbnail, ...images, ...pollThumbs]
    : [...images, ...pollThumbs]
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
    if (!bsky.isType(appBskyEmbedGalleryViewImage, item)) continue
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
