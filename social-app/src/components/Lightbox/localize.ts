import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {type ImageSource} from '#/components/Lightbox/types'

/**
 * Filter lightbox images down to local assets and remap the selected index.
 * Profile avatars/banners and post media all use this path, so a stale cached
 * external URL can never reach the full-size image or thumbnail renderer.
 *
 * Returns undefined when no image survives, so callers do not open an empty
 * lightbox.
 */
export function localizeLightboxImages(
  images: ImageSource[],
  index: number,
): {images: ImageSource[]; index: number} | undefined {
  const kept: {image: ImageSource; originalIndex: number}[] = []

  for (let originalIndex = 0; originalIndex < images.length; originalIndex++) {
    const image = images[originalIndex]
    const uri = resolveLocalAssetUrl(image.uri)
    const thumbUri = resolveLocalAssetUrl(image.thumbUri) ?? uri
    if (!uri || !thumbUri) continue
    kept.push({
      image: {...image, uri, thumbUri},
      originalIndex,
    })
  }

  if (kept.length === 0) return undefined

  let nextIndex = kept.findIndex(entry => entry.originalIndex === index)
  if (nextIndex === -1) {
    // The selected item was external: open the nearest surviving item instead.
    nextIndex = Math.max(0, Math.min(index, kept.length - 1))
  }

  return {
    images: kept.map(entry => entry.image),
    index: nextIndex,
  }
}
