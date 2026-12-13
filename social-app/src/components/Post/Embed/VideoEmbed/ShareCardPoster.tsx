import {View} from 'react-native'

import {atoms as a} from '#/alf'
import {Image} from '#/components/images/AuthenticatedImage'
import {ConstrainedImage} from '#/components/images/AutoSizedImage'
import {PlayButtonIcon} from '#/components/video/PlayButtonIcon'
import {type app} from '#/lexicons'

/**
 * Static video poster for image-capture contexts. Mounting a real video
 * surface produces black frames in view-shot/html2canvas, so the share card
 * only draws the local thumbnail and a play badge.
 */
export function VideoShareCardPoster({
  embed,
  thumbnail,
}: {
  embed: app.bsky.embed.video.View
  thumbnail: string
}) {
  const dims = embed.aspectRatio
  const aspectRatio =
    dims && dims.height > 0 ? dims.width / dims.height : undefined
  // Match the feed's 1:2 portrait limit so the poster keeps a familiar shape.
  const constrained =
    aspectRatio !== undefined ? Math.max(aspectRatio, 1 / 2) : undefined

  return (
    <View style={[a.pt_xs]}>
      <ConstrainedImage
        aspectRatio={constrained || 1}
        minMobileAspectRatio={14 / 9}
        showPlaceholder={false}>
        <View
          style={[
            a.flex_1,
            a.align_center,
            a.justify_center,
            {backgroundColor: '#000'},
          ]}>
          <Image
            source={{uri: thumbnail}}
            contentFit="cover"
            transition={0}
            cachePolicy="memory-disk"
            accessibilityLabel={embed.alt}
            accessibilityHint=""
            accessibilityIgnoresInvertColors
            style={[a.absolute, a.inset_0]}
          />
          <PlayButtonIcon />
        </View>
      </ConstrainedImage>
    </View>
  )
}
