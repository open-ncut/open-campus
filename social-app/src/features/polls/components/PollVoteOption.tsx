import {Pressable, type StyleProp, type ViewStyle} from 'react-native'
import {useLingui} from '@lingui/react/macro'

import {atoms as a, useTheme, utils} from '#/alf'
import {Text} from '#/components/Typography'
import {
  LABEL_LINE_HEIGHT,
  OPTION_MIN_HEIGHT,
  OPTION_PADDING_X,
  OPTION_PADDING_Y,
} from './constants'

/**
 * X-style outlined pill for an unvoted option, shared by text-only polls and
 * the caption row beneath image poll choices.
 */
export function PollVoteOption({
  index,
  option,
  disabled,
  dimmed,
  onVote,
  style,
}: {
  index: number
  option: {text: string}
  disabled: boolean
  dimmed: boolean
  onVote: (index: number) => void
  style?: StyleProp<ViewStyle>
}) {
  const t = useTheme()
  const {t: l} = useLingui()

  return (
    <Pressable
      testID={`pollOptionBtn-${index}`}
      accessibilityRole="button"
      accessibilityLabel={l`Vote for ${option.text}`}
      accessibilityHint={l`Votes cannot be changed after they are submitted`}
      disabled={disabled}
      onPress={() => onVote(index)}
      style={({pressed}) => [
        a.relative,
        a.w_full,
        a.align_center,
        a.justify_center,
        a.overflow_hidden,
        a.border,
        a.rounded_full,
        a.curve_continuous,
        t.atoms.border_contrast_low,
        {
          minHeight: OPTION_MIN_HEIGHT,
          paddingHorizontal: OPTION_PADDING_X,
          paddingVertical: OPTION_PADDING_Y,
        },
        pressed && {
          backgroundColor: utils.alpha(t.palette.primary_500, 0.15),
        },
        dimmed && {opacity: 0.5},
        style,
      ]}>
      <Text
        emoji
        style={[
          a.w_full,
          a.text_md,
          a.font_bold,
          a.text_center,
          {
            lineHeight: LABEL_LINE_HEIGHT,
            color: t.palette.primary_500,
          },
        ]}>
        {option.text}
      </Text>
    </Pressable>
  )
}
