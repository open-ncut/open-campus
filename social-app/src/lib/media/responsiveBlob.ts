import {IS_WEB} from '#/env'

const LOCAL_BLOB_PATH_RE =
  /^(?:https?:\/\/[^/?#]+)?\/blobs\/bafkrei[a-z2-7]{51}[aeimquy4]$/

export type ResponsiveImageSource = {
  uri: string
  srcset?: string
  sizes?: string
}

/**
 * Returns true when `uri` is a canonical local `/blobs/<cid>` URL with no
 * existing query string or fragment.
 */
export function isResizableLocalBlobUrl(uri: string): boolean {
  return LOCAL_BLOB_PATH_RE.test(uri)
}

/**
 * Builds a responsive image source for feed thumbnails backed by local blobs.
 * Fullsize lightbox URLs must bypass this helper so they load original bytes.
 */
export function buildResponsiveThumbSource(
  uri: string,
  mode: 'grid' | 'single',
): ResponsiveImageSource {
  if (!isResizableLocalBlobUrl(uri) || !IS_WEB) {
    return {uri}
  }
  if (mode === 'grid') {
    return {
      uri: `${uri}?w=360`,
      srcset: `${uri}?w=240 240w, ${uri}?w=360 360w, ${uri}?w=640 640w`,
      sizes: '(max-width: 600px) 45vw, 270px',
    }
  }
  return {
    uri: `${uri}?w=640`,
    srcset: `${uri}?w=360 360w, ${uri}?w=640 640w, ${uri}?w=960 960w`,
    sizes: '(max-width: 600px) 88vw, 540px',
  }
}

/**
 * Builds a responsive image source for avatars backed by local blobs.
 */
export function buildResponsiveAvatarSource(
  uri: string,
  size: number,
): ResponsiveImageSource {
  if (!isResizableLocalBlobUrl(uri) || !IS_WEB) {
    return {uri}
  }
  const w = size <= 48 ? 96 : 240
  return {
    uri: `${uri}?w=${w}`,
    srcset:
      size <= 48
        ? `${uri}?w=96 1x, ${uri}?w=240 2x`
        : `${uri}?w=240 1x, ${uri}?w=360 2x`,
  }
}
