import {Pressable, View} from 'react-native'
import {msg, plural} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'

import {atoms as a, useTheme, utils} from '#/alf'
import {Check_Stroke2_Corner0_Rounded as Check} from '#/components/icons/Check'
import {Image} from '#/components/images/AuthenticatedImage'
import {Text} from '#/components/Typography'
import {type EmbedType} from '#/types/bsky/post'

/*
 * Mirrors the compact poll card metrics: 15/20 option type, 36px vote row,
 * 48px result row, 8px row gap, and reserved right-edge percentage column.
 */
const OPTION_GAP = 8
const OPTION_MIN_HEIGHT = 36
const RESULT_MIN_HEIGHT = 48
const RESULT_WITH_IMAGE_MIN_HEIGHT = 56
const RESULT_THUMB_SIZE = 36
const OPTION_PADDING_X = 16
const OPTION_PADDING_Y = 8
const PERCENT_MIN_WIDTH = 48
const PERCENT_GAP = 12
const LABEL_LINE_HEIGHT = 20

export type PollOptionImage = {uri: string; key: string}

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

  const resultFill = utils.alpha(
    t.scheme === 'light' ? t.palette.black : t.palette.white,
    0.3,
  )
  const winnerFill = utils.alpha(t.palette.primary_500, 0.58)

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

  return (
    <View style={[{gap: OPTION_GAP}]}>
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

        const rowStyle = [
          a.relative,
          a.flex_row,
          a.align_center,
          a.overflow_hidden,
          a.border,
          t.atoms.border_contrast_low,
          a.rounded_full,
          {
            minHeight: showResults
              ? hasOptionImages
                ? RESULT_WITH_IMAGE_MIN_HEIGHT
                : RESULT_MIN_HEIGHT
              : OPTION_MIN_HEIGHT,
            paddingHorizontal: OPTION_PADDING_X,
            paddingVertical: OPTION_PADDING_Y,
          },
        ]

        if (showResults) {
          return (
            <View
              key={index}
              testID={`pollResultRow-${index}`}
              accessibilityLabel={_(
                msg`${option.text}: ${percent}, ${plural(votes, {
                  one: '# vote',
                  other: '# votes',
                })}`,
              )}
              accessibilityHint={_(msg`Poll result`)}
              accessibilityState={{selected}}
              style={rowStyle}>
              {share > 0 ? (
                <View
                  pointerEvents="none"
                  style={{
                    position: 'absolute',
                    top: 0,
                    bottom: 0,
                    left: 0,
                    width: `${share * 100}%`,
                    borderRadius: 999,
                    backgroundColor: isWinner ? winnerFill : resultFill,
                  }}
                />
              ) : null}
              <View
                style={[a.flex_row, a.align_center, a.flex_1, {minWidth: 0}]}>
                {image ? (
                  <Image
                    testID={`pollResultThumb-${index}`}
                    source={{uri: image.uri}}
                    contentFit="cover"
                    style={[
                      a.rounded_sm,
                      t.atoms.bg_contrast_25,
                      {
                        width: RESULT_THUMB_SIZE,
                        height: RESULT_THUMB_SIZE,
                        marginRight: 10,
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
                <Text
                  emoji
                  style={[
                    a.text_md,
                    isWinner && a.font_bold,
                    {lineHeight: LABEL_LINE_HEIGHT, flexShrink: 1},
                  ]}>
                  {option.text}
                </Text>
                <View style={{width: 20, flexShrink: 0}}>
                  {selected ? (
                    <Check
                      width={16}
                      height={16}
                      fill={t.palette.primary_500}
                      style={{marginLeft: 4}}
                    />
                  ) : null}
                </View>
              </View>
              <Text
                style={[
                  a.text_md,
                  isWinner && a.font_bold,
                  {
                    lineHeight: LABEL_LINE_HEIGHT,
                    marginLeft: PERCENT_GAP,
                    minWidth: PERCENT_MIN_WIDTH,
                    textAlign: 'right',
                  },
                ]}>
                {percent}
              </Text>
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
              ...rowStyle,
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
