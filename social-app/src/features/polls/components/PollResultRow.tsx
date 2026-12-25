import {Pressable, View} from 'react-native'
import {plural} from '@lingui/core/macro'
import {useLingui} from '@lingui/react/macro'

import {atoms as a, useTheme, utils} from '#/alf'
import {CircleCheck_Stroke2_Corner0_Rounded as CircleCheck} from '#/components/icons/Circle'
import {Image} from '#/components/images/AuthenticatedImage'
import {Text} from '#/components/Typography'
import {
  IMAGE_RESULT_MIN_HEIGHT,
  LABEL_LINE_HEIGHT,
  RESULT_FILL_ALPHA,
  RESULT_MIN_HEIGHT,
  RESULT_PADDING_X,
  RESULT_PADDING_Y,
  RESULT_PERCENT_GAP,
  RESULT_PERCENT_MIN_WIDTH,
  RESULT_THUMB_RADIUS,
  RESULT_THUMB_SIZE,
  WINNER_FILL_ALPHA,
} from './constants'
import {type PollOptionImage} from './types'

/**
 * One X-style result row: a borderless square progress bar with a clipped
 * share fill, optional 48px option thumbnail, selection checkmark,
 * right-aligned percentage, and final-results winner emphasis (brand wash
 * fill with bold label and percentage).
 */
export function PollResultRow({
  index,
  option,
  share,
  percent,
  selected,
  isWinner,
  hasOptionImages,
  image,
  onOpenImage,
  onImageError,
}: {
  index: number
  option: {text: string; votes?: number}
  share: number
  percent: string
  selected: boolean
  isWinner: boolean
  hasOptionImages: boolean
  image?: PollOptionImage
  onOpenImage: (index: number) => void
  onImageError: (key: string) => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const resultFill = isWinner
    ? utils.alpha(t.palette.primary_500, WINNER_FILL_ALPHA)
    : utils.alpha(t.palette.contrast_1000, RESULT_FILL_ALPHA)
  const votes = option.votes ?? 0

  const accessibilityProps = {
    accessibilityLabel: l`${option.text}: ${percent}, ${plural(votes, {
      one: '# vote',
      other: '# votes',
    })}`,
    accessibilityHint: l`Poll result`,
    accessibilityState: {selected},
  }

  return (
    <View
      testID={`pollResultRow-${index}`}
      {...accessibilityProps}
      style={[a.flex_row, a.align_center, a.gap_sm]}>
      {image ? (
        <Pressable
          testID={`pollResultThumbButton-${index}`}
          accessibilityRole="button"
          accessibilityLabel={l`Open ${option.text} image`}
          accessibilityHint={l`Opens full image`}
          onPress={() => onOpenImage(index)}
          style={({pressed}) => [
            a.overflow_hidden,
            a.curve_continuous,
            t.atoms.bg_contrast_25,
            {
              width: RESULT_THUMB_SIZE,
              height: RESULT_THUMB_SIZE,
              borderRadius: RESULT_THUMB_RADIUS,
              flexShrink: 0,
            },
            pressed && {opacity: 0.9},
          ]}>
          <Image
            testID={`pollResultThumb-${index}`}
            source={image.thumbSource}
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
        </Pressable>
      ) : null}

      <View
        testID={`pollResultPill-${index}`}
        style={[
          a.relative,
          a.flex_1,
          a.flex_row,
          a.align_center,
          a.overflow_hidden,
          a.rounded_xs,
          {
            minWidth: 0,
            minHeight: hasOptionImages
              ? IMAGE_RESULT_MIN_HEIGHT
              : RESULT_MIN_HEIGHT,
            paddingHorizontal: RESULT_PADDING_X,
            paddingVertical: RESULT_PADDING_Y,
          },
        ]}>
        {share > 0 ? (
          <View
            testID={`pollResultBar-${index}`}
            pointerEvents="none"
            style={[
              a.rounded_xs,
              {
                position: 'absolute',
                top: 0,
                bottom: 0,
                left: 0,
                width: `${share * 100}%`,
                backgroundColor: resultFill,
              },
            ]}
          />
        ) : null}

        <View
          style={[a.flex_row, a.align_center, a.flex_1, {gap: 4, minWidth: 0}]}>
          <Text
            emoji
            style={[
              a.text_md,
              t.atoms.text,
              isWinner && a.font_bold,
              {lineHeight: LABEL_LINE_HEIGHT, flexShrink: 1},
            ]}>
            {option.text}
          </Text>
          {selected ? (
            <CircleCheck
              width={16}
              height={16}
              fill={t.palette.primary_500}
              style={{flexShrink: 0}}
            />
          ) : null}
        </View>

        <Text
          style={[
            a.text_md,
            t.atoms.text,
            isWinner && a.font_bold,
            {
              lineHeight: LABEL_LINE_HEIGHT,
              marginLeft: RESULT_PERCENT_GAP,
              minWidth: RESULT_PERCENT_MIN_WIDTH,
              textAlign: 'right',
              fontVariant: ['tabular-nums'],
            },
          ]}>
          {percent}
        </Text>
      </View>
    </View>
  )
}
