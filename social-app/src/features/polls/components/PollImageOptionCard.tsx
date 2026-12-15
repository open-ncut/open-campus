import {Pressable, View} from 'react-native'
import {useLingui} from '@lingui/react/macro'

import {atoms as a, useTheme} from '#/alf'
import {Image} from '#/components/images/AuthenticatedImage'
import {IMAGE_CARD_RADIUS, IMAGE_CARD_WIDTH} from './constants'
import {PollVoteOption} from './PollVoteOption'
import {type PollOptionImage} from './types'

/**
 * One slide of the pre-vote image carousel: a 240px square image frame with a
 * separate X-style vote pill underneath.
 */
export function PollImageOptionCard({
  index,
  option,
  image,
  disabled,
  dimmed,
  onVote,
  onOpenImage,
  onImageError,
}: {
  index: number
  option: {text: string}
  image?: PollOptionImage
  disabled: boolean
  dimmed: boolean
  onVote: (index: number) => void
  onOpenImage: (index: number) => void
  onImageError: (key: string) => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()

  return (
    <View testID={`pollOptionCard-${index}`} style={{width: IMAGE_CARD_WIDTH}}>
      <Pressable
        testID={`pollOptionImageButton-${index}`}
        accessibilityRole="button"
        accessibilityLabel={l`Open ${option.text} image`}
        accessibilityHint={l`Opens full image`}
        disabled={!image}
        onPress={() => onOpenImage(index)}
        style={({pressed}) => [
          a.relative,
          a.w_full,
          a.overflow_hidden,
          a.border,
          a.curve_continuous,
          t.atoms.border_contrast_low,
          t.atoms.bg_contrast_25,
          {
            aspectRatio: 1,
            borderRadius: IMAGE_CARD_RADIUS,
          },
          pressed && {opacity: 0.9},
        ]}>
        {image ? (
          <Image
            testID={`pollOptionImage-${index}`}
            source={image.cardSource}
            contentFit="cover"
            style={[a.w_full, a.h_full]}
            accessible
            accessibilityLabel={option.text}
            accessibilityHint=""
            accessibilityIgnoresInvertColors
            loading="lazy"
            useAppleWebpCodec
            onError={() => onImageError(image.key)}
          />
        ) : null}
      </Pressable>

      <PollVoteOption
        index={index}
        option={option}
        disabled={disabled}
        dimmed={dimmed}
        onVote={onVote}
        style={[a.mt_sm]}
      />
    </View>
  )
}
