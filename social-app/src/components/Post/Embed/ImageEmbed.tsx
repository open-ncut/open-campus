import {useRef} from 'react'
import {View} from 'react-native'
import {type AnimatedRef} from 'react-native-reanimated'

import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {atoms as a, tokens} from '#/alf'
import {Image} from '#/components/images/AuthenticatedImage'
import {AutoSizedImage} from '#/components/images/AutoSizedImage'
import {Gallery} from '#/components/images/Gallery'
import {ImageLayoutGrid} from '#/components/images/ImageLayoutGrid'
import {
  type LightboxMetricsContext,
  useLightboxControls,
} from '#/components/Lightbox/state'
import {type Dimensions} from '#/components/Lightbox/types'
import {ImageContextMenu} from '#/components/Post/Embed/ImageContextMenu'
import {PostEmbedViewContext} from '#/components/Post/Embed/types'
import {useAnalytics} from '#/analytics'
import {IS_ANDROID} from '#/env'
import {type app} from '#/lexicons'
import {
  viewImage as appBskyEmbedGalleryViewImage,
} from '#/lexicons/app/bsky/embed/gallery'
import * as bsky from '#/types/bsky'
import {type EmbedType} from '#/types/bsky/post'
import {type CommonProps} from './types'

const MAX_GRID_IMAGES = 4

export function ImageEmbed({
  embed,
  ...rest
}: CommonProps & {
  embed: EmbedType<'images'> | EmbedType<'gallery'>
}) {
  const ax = useAnalytics()
  const {openLightbox} = useLightboxControls()
  const rawImages: app.bsky.embed.images.ViewImage[] =
    embed.type === 'gallery'
      ? embed.view.items
          .filter(item => bsky.isType(appBskyEmbedGalleryViewImage, item))
          .map(item => ({
            thumb: item.thumbnail,
            fullsize: item.fullsize,
            alt: item.alt,
            aspectRatio: item.aspectRatio,
          }))
      : embed.view.images
  /*
   * Drop every image that is not backed by a same-origin local blob. A post
   * record can carry arbitrary URLs; the closed client must not turn those
   * into automatic image requests even if they bypassed the server.
   */
  const images: app.bsky.embed.images.ViewImage[] = rawImages.flatMap(image => {
    const thumb = resolveLocalAssetUrl(image.thumb)
    const fullsize = resolveLocalAssetUrl(image.fullsize)
    return thumb && fullsize
      ? [
          {
            ...image,
            thumb: thumb as app.bsky.embed.images.ViewImage['thumb'],
            fullsize: fullsize as app.bsky.embed.images.ViewImage['fullsize'],
          },
        ]
      : []
  })
  const isShareCard = rest.viewContext === PostEmbedViewContext.ShareCard
  /*
   * The share card is captured as a static image, so it must show every image
   * at once. Force the grid instead of the swipeable carousel.
   */
  const useExpandedLayout =
    !isShareCard &&
    (embed.type === 'gallery'
      ? images.length > MAX_GRID_IMAGES
      : ax.features.enabled(ax.features.PostGalleryEmbedEnable))

  const layout: 'single' | 'grid' | 'carousel' =
    images.length === 1 ? 'single' : useExpandedLayout ? 'carousel' : 'grid'

  const postContext = rest.post
    ? {
        postUri: rest.post.uri,
        postAuthorDid: rest.post.author.did,
        feedDescriptor: rest.feedDescriptor,
      }
    : undefined
  const metricsContext: LightboxMetricsContext | undefined = postContext
    ? {layout, ...postContext}
    : undefined

  // Captured from AutoSizedImage so the peek-commit handler can reuse the same
  // ref + dims that a tap would — keeps the lightbox's return animation intact.
  const singleContainerRef = useRef<AnimatedRef | null>(null)
  const singleDimsRef = useRef<Dimensions | null>(null)

  if (images.length > 0) {
    const items = images.map(img => ({
      uri: img.fullsize,
      thumbUri: img.thumb,
      alt: img.alt,
      dimensions: img.aspectRatio ?? null,
    }))
    const onPress = (
      index: number,
      refs: AnimatedRef[],
      fetchedDims: (Dimensions | null)[],
      onIndexChange?: (index: number) => void,
    ) => {
      if (postContext) {
        ax.metric('post:photoEmbed:open', {
          layout,
          fromImage: index + 1,
          totalImages: images.length,
          ...postContext,
        })
      }
      /** Screen-reader galleries supply only the selected image's thumbnail. */
      const selectedOnly = refs.length === 1 && images.length > 1
      openLightbox({
        images: items.map((item, i) => ({
          ...item,
          thumbRect: null,
          thumbRef: selectedOnly
            ? i === index
              ? refs[0]
              : null
            : (refs[i] ?? null),
          thumbDimensions: selectedOnly
            ? i === index
              ? (fetchedDims[0] ?? null)
              : null
            : (fetchedDims[i] ?? null),
          thumbBorderRadius: tokens.borderRadius.md,
          type: 'image',
        })),
        index,
        metricsContext,
        onIndexChange,
      })
    }
    const onPressIn = (_: number) => {
      // Glide can't reuse the prefetch for the lightbox, so it'd just download twice
      if (IS_ANDROID) return
      setImmediate(() => {
        void Image.prefetch(
          items.map(i => i.uri),
          'memory',
        )
      })
    }

    if (images.length === 1) {
      const image = images[0]
      const aspect =
        image.aspectRatio && image.aspectRatio.height > 0
          ? image.aspectRatio.width / image.aspectRatio.height
          : undefined
      const openFromSingle = () => {
        if (singleContainerRef.current) {
          onPress(0, [singleContainerRef.current], [singleDimsRef.current])
        }
      }

      return (
        <View style={[a.mt_sm, rest.style]}>
          <ImageContextMenu
            fullsizeUri={image.fullsize}
            thumbUri={image.thumb}
            aspectRatio={aspect}
            borderRadius={tokens.borderRadius.md}
            onPreviewPress={openFromSingle}>
            <AutoSizedImage
              crop={
                rest.viewContext === PostEmbedViewContext.ThreadHighlighted ||
                isShareCard
                  ? 'none'
                  : 'constrained'
              }
              image={image}
              onContainerRef={ref => {
                singleContainerRef.current = ref
              }}
              onDimsChange={dims => {
                singleDimsRef.current = dims
              }}
              onPress={(containerRef, dims) =>
                onPress(0, [containerRef], [dims])
              }
              onPressIn={() => onPressIn(0)}
            />
          </ImageContextMenu>
        </View>
      )
    }

    if (useExpandedLayout) {
      return (
        <View style={[a.mt_sm, rest.style]}>
          <Gallery
            images={images}
            onPress={onPress}
            onPressIn={onPressIn}
            viewContext={rest.viewContext}
            isWithinQuote={rest.isWithinQuote}
            metricsPostContext={postContext}
          />
        </View>
      )
    }

    /*
     * ImageLayoutGrid only lays out up to four cells. A larger share-card
     * gallery stays a grid and shows the first four images rather than
     * falling through to nothing.
     */
    const gridImages = isShareCard ? images.slice(0, MAX_GRID_IMAGES) : images

    return (
      <View style={[a.mt_sm, rest.style]}>
        <ImageLayoutGrid
          images={gridImages}
          onPress={onPress}
          onPressIn={onPressIn}
          viewContext={rest.viewContext}
          isWithinQuote={rest.isWithinQuote}
        />
      </View>
    )
  }
}
