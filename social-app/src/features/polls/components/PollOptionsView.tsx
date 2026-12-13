import {Pressable, View} from 'react-native'
import {plural} from '@lingui/core/macro'
import {useLingui} from '@lingui/react/macro'

import {atoms as a, useTheme, utils} from '#/alf'
import {CircleCheck_Stroke2_Corner0_Rounded as CircleCheck} from '#/components/icons/Circle'
import {Image_Stroke2_Corner2_Rounded as ImageIcon} from '#/components/icons/Image'
import {Image} from '#/components/images/AuthenticatedImage'
import {Text} from '#/components/Typography'
import {type EmbedType} from '#/types/bsky/post'

/*
 * Unified 4px sharp (`a.rounded_xs`) poll geometry across pre-vote and
 * post-vote states for both text-only and image polls.
 */
const ROW_GAP = 8
const OPTION_MIN_HEIGHT = 38
const RESULT_MIN_HEIGHT = 38
const RESULT_BAR_MIN_WIDTH = 6
const RESULT_IMAGE_ROW_MIN_HEIGHT = 60
const RESULT_THUMB_SIZE = 60
const OPTION_PADDING_X = 12
const OPTION_PADDING_Y = 8
const RESULT_PADDING_X = 12
const RESULT_PADDING_Y = 8
const PERCENT_MIN_WIDTH = 44
const PERCENT_GAP = 12
const LABEL_LINE_HEIGHT = 20

type PollOptionImage = {uri: string; key: string}

export function PollOptionsView({
  view,
  optionImages,
  hasOptionImages,
  totalVotes,
  maxVotes,
  showResults,
  isClosed,
  canVote,
  isReadOnly = false,
  isVotePending,
  onVote,
  onImageError,
}: {
  view: EmbedType<'poll'>['view']
  optionImages: (PollOptionImage | undefined)[]
  hasOptionImages: boolean
  totalVotes: number
  maxVotes: number
  showResults: boolean
  isClosed: boolean
  canVote: boolean
  isReadOnly?: boolean
  isVotePending: boolean
  onVote: (index: number) => void
  onImageError: (key: string) => void
}) {
  const t = useTheme()
  const {t: l, i18n} = useLingui()

  const optionIdleFill = utils.alpha(
    t.palette.primary_500,
    t.scheme === 'light' ? 0.06 : 0.12,
  )
  const optionPressedFill = utils.alpha(
    t.palette.primary_500,
    t.scheme === 'light' ? 0.14 : 0.22,
  )
  const resultFill =
    t.scheme === 'light' ? t.palette.contrast_100 : t.palette.contrast_200
  const selectedFill = utils.alpha(
    t.palette.primary_500,
    t.scheme === 'light' ? 0.18 : 0.3,
  )
  const winnerFill = utils.alpha(
    t.palette.primary_500,
    t.scheme === 'light' ? 0.34 : 0.48,
  )

  const shouldDimDisabled = isVotePending || (!canVote && !isReadOnly)

  if (!showResults && hasOptionImages) {
    const optionRows: {
      option: (typeof view.options)[number]
      index: number
      image?: PollOptionImage
    }[][] = []
    for (let i = 0; i < view.options.length; i += 2) {
      optionRows.push(
        view.options.slice(i, i + 2).map((option, offset) => {
          const index = i + offset
          return {option, index, image: optionImages[index]}
        }),
      )
    }

    return (
      <View testID="pollImageGrid" style={[{gap: ROW_GAP}]}>
        {optionRows.map((row, rowIndex) => {
          const aspectRatio = row.length === 1 ? 2 : 1
          return (
            <View key={rowIndex} style={[a.flex_row, {gap: ROW_GAP}]}>
              {row.map(({option, index, image}) => {
                const isDisabled = !canVote || isVotePending
                return (
                  <Pressable
                    key={index}
                    testID={`pollOptionCard-${index}`}
                    accessibilityRole="button"
                    accessibilityLabel={l`Vote for ${option.text}`}
                    accessibilityHint={l`Votes cannot be changed after they are submitted`}
                    disabled={isDisabled}
                    onPress={() => onVote(index)}
                    style={({pressed}) => [
                      a.flex_1,
                      a.flex_col,
                      a.overflow_hidden,
                      a.border,
                      a.rounded_xs,
                      t.atoms.bg_contrast_25,
                      {borderColor: t.palette.primary_500},
                      pressed && {
                        backgroundColor: optionPressedFill,
                      },
                      shouldDimDisabled && {opacity: 0.5},
                    ]}>
                    <View
                      style={[
                        a.w_full,
                        a.align_center,
                        a.justify_center,
                        a.overflow_hidden,
                        t.atoms.bg_contrast_50,
                        {aspectRatio},
                      ]}>
                      {image ? (
                        <Image
                          testID={`pollOptionImage-${index}`}
                          source={{uri: image.uri}}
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
                      ) : (
                        <ImageIcon
                          width={24}
                          height={24}
                          fill={t.palette.contrast_400}
                        />
                      )}
                    </View>
                    <View
                      style={[
                        a.flex_1,
                        a.justify_center,
                        a.border_t,
                        t.atoms.border_contrast_low,
                        a.px_sm,
                        a.py_sm,
                        {backgroundColor: optionIdleFill},
                      ]}>
                      <Text
                        emoji
                        style={[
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
                    </View>
                  </Pressable>
                )
              })}
            </View>
          )
        })}
      </View>
    )
  }

  return (
    <View style={[{gap: ROW_GAP}]}>
      {view.options.map((option, index) => {
        const votes = option.votes ?? 0
        const share = totalVotes > 0 ? votes / totalVotes : 0
        const percent = i18n.number(share, {
          style: 'percent',
          maximumFractionDigits: 1,
        })
        const selected = view.viewerVote === index
        const isWinner = isClosed && votes > 0 && votes === maxVotes
        const image = optionImages[index]

        if (showResults) {
          const highlightSelected = selected && !isWinner
          const barFill = isWinner
            ? winnerFill
            : selected
              ? selectedFill
              : resultFill

          const resultContent = (
            <>
              {share > 0 ? (
                <View
                  testID={`pollResultBar-${index}`}
                  pointerEvents="none"
                  style={{
                    position: 'absolute',
                    top: 0,
                    bottom: 0,
                    left: 0,
                    width: `${share * 100}%`,
                    minWidth: RESULT_BAR_MIN_WIDTH,
                    backgroundColor: barFill,
                  }}
                />
              ) : null}
              <View
                style={[
                  a.flex_row,
                  a.align_center,
                  a.flex_1,
                  {minWidth: 0, gap: 6},
                ]}>
                <Text
                  emoji
                  style={[
                    a.text_md,
                    t.atoms.text,
                    isWinner && a.font_bold,
                    highlightSelected && {color: t.palette.primary_500},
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
                  highlightSelected && {color: t.palette.primary_500},
                  {
                    lineHeight: LABEL_LINE_HEIGHT,
                    marginLeft: PERCENT_GAP,
                    minWidth: PERCENT_MIN_WIDTH,
                    textAlign: 'right',
                    fontVariant: ['tabular-nums'],
                  },
                ]}>
                {percent}
              </Text>
            </>
          )

          const accessibilityProps = {
            accessibilityLabel: l`${option.text}: ${percent}, ${plural(votes, {
              one: '# vote',
              other: '# votes',
            })}`,
            accessibilityHint: l`Poll result`,
            accessibilityState: {selected},
          }

          if (hasOptionImages) {
            return (
              <View
                key={index}
                testID={`pollResultRow-${index}`}
                {...accessibilityProps}
                style={[
                  a.flex_row,
                  a.align_stretch,
                  a.overflow_hidden,
                  a.border,
                  a.rounded_xs,
                  t.atoms.bg_contrast_25,
                  selected
                    ? {borderColor: t.palette.primary_500}
                    : t.atoms.border_contrast_low,
                  {minHeight: RESULT_IMAGE_ROW_MIN_HEIGHT},
                ]}>
                <View
                  style={[
                    a.align_center,
                    a.justify_center,
                    a.border_r,
                    t.atoms.bg_contrast_50,
                    t.atoms.border_contrast_low,
                    {
                      width: RESULT_THUMB_SIZE,
                      minHeight: RESULT_THUMB_SIZE,
                      alignSelf: 'stretch',
                      flexShrink: 0,
                    },
                  ]}>
                  {image ? (
                    <Image
                      testID={`pollResultThumb-${index}`}
                      source={{uri: image.uri}}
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
                  ) : (
                    <ImageIcon
                      width={20}
                      height={20}
                      fill={t.palette.contrast_400}
                    />
                  )}
                </View>
                <View
                  style={[
                    a.relative,
                    a.flex_1,
                    a.flex_row,
                    a.align_center,
                    a.overflow_hidden,
                    {
                      paddingHorizontal: RESULT_PADDING_X,
                      paddingVertical: RESULT_PADDING_Y,
                    },
                  ]}>
                  {resultContent}
                </View>
              </View>
            )
          }

          return (
            <View
              key={index}
              testID={`pollResultRow-${index}`}
              {...accessibilityProps}
              style={[
                a.relative,
                a.flex_row,
                a.align_center,
                a.overflow_hidden,
                a.border,
                a.rounded_xs,
                t.atoms.bg_contrast_25,
                selected
                  ? {borderColor: t.palette.primary_500}
                  : t.atoms.border_contrast_low,
                {
                  minHeight: RESULT_MIN_HEIGHT,
                  paddingHorizontal: RESULT_PADDING_X,
                  paddingVertical: RESULT_PADDING_Y,
                },
              ]}>
              {resultContent}
            </View>
          )
        }

        const isDisabled = !canVote || isVotePending
        return (
          <Pressable
            key={index}
            testID={`pollOptionBtn-${index}`}
            accessibilityRole="button"
            accessibilityLabel={l`Vote for ${option.text}`}
            accessibilityHint={l`Votes cannot be changed after they are submitted`}
            disabled={isDisabled}
            onPress={() => onVote(index)}
            style={({pressed}) => [
              a.relative,
              a.flex_row,
              a.align_center,
              a.justify_center,
              a.overflow_hidden,
              a.border,
              a.rounded_xs,
              {
                borderColor: t.palette.primary_500,
                backgroundColor: pressed ? optionPressedFill : optionIdleFill,
                minHeight: OPTION_MIN_HEIGHT,
                paddingHorizontal: OPTION_PADDING_X,
                paddingVertical: OPTION_PADDING_Y,
              },
              shouldDimDisabled && {opacity: 0.5},
            ]}>
            <Text
              emoji
              style={[
                a.text_md,
                a.font_bold,
                a.flex_1,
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
      })}
    </View>
  )
}
