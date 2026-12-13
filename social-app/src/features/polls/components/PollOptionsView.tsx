import {Pressable, View} from 'react-native'
import {msg, plural} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'

import {atoms as a, useTheme, utils} from '#/alf'
import {CircleCheck_Stroke2_Corner0_Rounded as CircleCheck} from '#/components/icons/Circle'
import {Image} from '#/components/images/AuthenticatedImage'
import {Text} from '#/components/Typography'
import {type EmbedType} from '#/types/bsky/post'

/*
 * X-style compact poll metrics:
 * - Pre-vote text options: 36px outlined pill buttons
 * - Text results: 34px borderless bars with 4px radius and 6px gap
 * - Image results: 60px rounded cards with flush 60px thumbnail and bar to the right
 */
const OPTION_GAP = 8
const RESULT_GAP = 6
const OPTION_MIN_HEIGHT = 36
const RESULT_MIN_HEIGHT = 34
const RESULT_BAR_MIN_WIDTH = 7
const RESULT_IMAGE_ROW_MIN_HEIGHT = 60
const RESULT_THUMB_SIZE = 60
const OPTION_PADDING_X = 16
const OPTION_PADDING_Y = 6
const RESULT_PADDING_X = 12
const RESULT_PADDING_Y = 6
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
  isVotePending: boolean
  onVote: (index: number) => void
  onImageError: (key: string) => void
}) {
  const t = useTheme()
  const {_, i18n} = useLingui()

  const resultFill =
    t.scheme === 'light' ? t.palette.contrast_100 : t.palette.contrast_200
  const winnerFill = utils.alpha(
    t.palette.primary_500,
    t.scheme === 'light' ? 0.34 : 0.48,
  )
  const selectedImageFill = utils.alpha(
    t.palette.primary_500,
    t.scheme === 'light' ? 0.16 : 0.28,
  )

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
      <View testID="pollImageGrid" style={[{gap: OPTION_GAP}]}>
        {optionRows.map((row, rowIndex) => {
          const aspectRatio = row.length === 1 ? 2 : 1
          return (
            <View key={rowIndex} style={[a.flex_row, {gap: OPTION_GAP}]}>
              {row.map(({option, index, image}) => {
                const isDisabled = !canVote || isVotePending
                return (
                  <Pressable
                    key={index}
                    testID={`pollOptionCard-${index}`}
                    accessibilityRole="button"
                    accessibilityLabel={_(msg`Vote for ${option.text}`)}
                    accessibilityHint={_(
                      msg`Votes cannot be changed after they are submitted`,
                    )}
                    disabled={isDisabled}
                    onPress={() => onVote(index)}
                    style={({pressed}) => [
                      a.flex_1,
                      a.flex_col,
                      a.overflow_hidden,
                      a.border,
                      t.atoms.border_contrast_low,
                      a.rounded_md,
                      !image && a.justify_center,
                      pressed && {
                        backgroundColor: utils.alpha(
                          t.palette.primary_500,
                          0.1,
                        ),
                      },
                      isDisabled && {opacity: 0.5},
                    ]}>
                    {image ? (
                      <>
                        <View
                          style={[
                            a.w_full,
                            a.overflow_hidden,
                            t.atoms.bg_contrast_25,
                            {aspectRatio},
                          ]}>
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
                        </View>
                        <View
                          style={[
                            a.flex_1,
                            a.justify_center,
                            a.border_t,
                            t.atoms.border_contrast_low,
                            a.px_sm,
                            a.py_sm,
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
                      </>
                    ) : (
                      <View
                        style={[
                          a.w_full,
                          a.align_center,
                          a.justify_center,
                          a.p_md,
                          {aspectRatio},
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
                    )}
                  </Pressable>
                )
              })}
            </View>
          )
        })}
      </View>
    )
  }

  const listGap = showResults && !hasOptionImages ? RESULT_GAP : OPTION_GAP

  return (
    <View style={[{gap: listGap}]}>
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
          const highlightSelected = hasOptionImages && selected && !isWinner
          const textColor = highlightSelected
            ? t.palette.primary_500
            : t.atoms.text.color
          const barFill = isWinner
            ? winnerFill
            : hasOptionImages && selected
              ? selectedImageFill
              : resultFill

          const resultContent = (
            <>
              {share > 0 ? (
                <View
                  testID={`pollResultBar-${index}`}
                  pointerEvents="none"
                  style={[
                    !hasOptionImages && a.rounded_xs,
                    {
                      position: 'absolute',
                      top: 0,
                      bottom: 0,
                      left: 0,
                      width: `${share * 100}%`,
                      minWidth: RESULT_BAR_MIN_WIDTH,
                      backgroundColor: barFill,
                    },
                  ]}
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
                    fill={textColor}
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
            accessibilityLabel: _(
              msg`${option.text}: ${percent}, ${plural(votes, {
                one: '# vote',
                other: '# votes',
              })}`,
            ),
            accessibilityHint: _(msg`Poll result`),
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
                  a.rounded_sm,
                  selected
                    ? {borderColor: t.palette.primary_500}
                    : t.atoms.border_contrast_low,
                  {minHeight: RESULT_IMAGE_ROW_MIN_HEIGHT},
                ]}>
                {image ? (
                  <Image
                    testID={`pollResultThumb-${index}`}
                    source={{uri: image.uri}}
                    contentFit="cover"
                    style={[
                      t.atoms.bg_contrast_25,
                      {
                        width: RESULT_THUMB_SIZE,
                        minHeight: RESULT_THUMB_SIZE,
                        alignSelf: 'stretch',
                        flexShrink: 0,
                      },
                    ]}
                    accessible
                    accessibilityLabel={option.text}
                    accessibilityHint=""
                    accessibilityIgnoresInvertColors
                    loading="lazy"
                    useAppleWebpCodec
                    onError={() => onImageError(image.key)}
                  />
                ) : null}
                <View
                  style={[
                    a.relative,
                    a.flex_1,
                    a.flex_row,
                    a.align_center,
                    a.overflow_hidden,
                    {
                      paddingHorizontal: RESULT_PADDING_X,
                      paddingVertical: OPTION_GAP,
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
                a.rounded_xs,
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
            accessibilityRole="button"
            accessibilityLabel={_(msg`Vote for ${option.text}`)}
            accessibilityHint={_(
              msg`Votes cannot be changed after they are submitted`,
            )}
            disabled={isDisabled}
            onPress={() => onVote(index)}
            style={({pressed}) => [
              a.relative,
              a.flex_row,
              a.align_center,
              a.justify_center,
              a.overflow_hidden,
              a.border,
              a.rounded_full,
              {
                borderColor: t.palette.primary_500,
                minHeight: OPTION_MIN_HEIGHT,
                paddingHorizontal: OPTION_PADDING_X,
                paddingVertical: OPTION_PADDING_Y,
              },
              pressed && {
                backgroundColor: utils.alpha(t.palette.primary_500, 0.1),
              },
              isDisabled && {opacity: 0.5},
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
