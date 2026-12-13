import {parseStarterPackUri} from '#/lib/strings/starter-pack'
import {type app} from '#/lexicons'
import {isBskyAppUrl} from '../strings/url-helpers'

export enum LikelyType {
  HTML,
  Text,
  Image,
  Video,
  Audio,
  AtpData,
  Other,
}

export interface LinkMeta {
  error?: string
  likelyType: LikelyType
  url: string
  title?: string
  description?: string
  image?: string
  author?: string
  /**
   * The AT-URI of the Atmosphere record representing this external content, if
   * it exists. Example: a site.standard.document record.
   */
  associatedRefs?: app.bsky.embed.external.External['associatedRefs']
  view?: app.bsky.embed.external.View
}

export function getLinkMeta(
  url: string,
  _timeout = 15e3,
  /** Kept for call sites that report when a metadata request starts. */
  _onFetchStart?: () => void,
): Promise<LinkMeta> {
  if (isBskyAppUrl(url) && !parseStarterPackUri(url)) {
    return Promise.resolve({
      likelyType: LikelyType.AtpData,
      url,
    })
  }

  let urlp
  try {
    urlp = new URL(url)
  } catch (e) {
    return Promise.resolve({
      error: 'Invalid URL',
      likelyType: LikelyType.Other,
      url,
    })
  }
  /*
   * Closed mode never fetches link previews. Callers still receive the URL so
   * they can store and display the link itself; title, description, and image
   * come only from the post record.
   */
  return Promise.resolve({
    likelyType: getLikelyType(urlp),
    url,
  })
}

const IMAGE_PATH_REGEX =
  /\.(?:apng|avif|bmp|gif|heic|heif|ico|jpe?g|jxl|png|svgz?|tiff?|webp)$/i

export function getLikelyType(url: URL | string): LikelyType {
  if (typeof url === 'string') {
    try {
      url = new URL(url)
    } catch (e) {
      return LikelyType.Other
    }
  }

  return IMAGE_PATH_REGEX.test(url.pathname)
    ? LikelyType.Image
    : LikelyType.HTML
}
