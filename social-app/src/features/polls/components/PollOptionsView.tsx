import {View} from 'react-native'
import {useLingui} from '@lingui/react/macro'

import * as Gallery from '#/components/Gallery'
import {ITEM_GAP} from '#/components/Gallery/const'
import {useLightboxControls} from '#/components/Lightbox/state'
import {type EmbedType} from '#/types/bsky/post'
import {
  IMAGE_CARD_GAP,
  IMAGE_CARD_RADIUS,
  IMAGE_CARD_WIDTH,
  OPTION_GAP,
  RESULT_GAP,
} from './constants'
import {PollImageOptionCard} from './PollImageOptionCard'
import {PollResultRow} from './PollResultRow'
import {PollVoteOption} from './PollVoteOption'
import {type PollOptionImage} from './types'

/*
 * Gallery's item gap is fixed at 8px; pad each slide by the remaining 4px so
 * image cards sit on X's 12px rhythm without replacing the shared carousel.
 */
const CARD_TRAILING_GAP = Math.max(0, IMAGE_CARD_GAP - ITEM_GAP)

export function PollOptionsView({
  view,
  optionImages,
  hasOptionImages,
  totalVotes,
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
  showResults: boolean
  isClosed: boolean
  canVote: boolean
  isReadOnly?: boolean
  isVotePending: boolean
  onVote: (index: number) => void
  onImageError: (key: string) => void
}) {
  const {t: l, i18n} = useLingui()
  const {openLightbox} = useLightboxControls()

  const isDisabled = !canVote || isVotePending
  const shouldDimDisabled = isVotePending || (!canVote && !isReadOnly)

  const openImage = (index: number) => {
    const images = view.options.flatMap((option, optionIndex) => {
      const image = optionImages[optionIndex]
      if (!image) return []
      return [
        {
          uri: image.uri,
          thumbUri: image.uri,
          alt: option.text,
          dimensions: null,
          thumbRect: null,
          thumbRef: null,
          thumbDimensions: null,
          thumbBorderRadius: IMAGE_CARD_RADIUS,
          type: 'image' as const,
        },
      ]
    })
    if (images.length === 0) return
    const lightboxIndex = optionImages.slice(0, index).filter(Boolean).length
    openLightbox({images, index: lightboxIndex})
  }

  if (!showResults) {
    if (!hasOptionImages) {
      return (
        <View testID="pollOptionList" style={[{gap: OPTION_GAP}]}>
          {view.options.map((option, index) => (
            <PollVoteOption
              key={index}
              index={index}
              option={option}
              disabled={isDisabled}
              dimmed={shouldDimDisabled}
              onVote={onVote}
            />
          ))}
        </View>
      )
    }

    return (
      <Gallery.Root label={l`Poll options`} testID="pollImageGrid" snapToItems>
        {view.options.map((option, index) => (
          <Gallery.Item key={index}>
            <View
              style={{
                width: IMAGE_CARD_WIDTH + CARD_TRAILING_GAP,
                paddingRight: CARD_TRAILING_GAP,
              }}>
              <PollImageOptionCard
                index={index}
                option={option}
                image={optionImages[index]}
                disabled={isDisabled}
                dimmed={shouldDimDisabled}
                onVote={onVote}
                onOpenImage={openImage}
                onImageError={onImageError}
              />
            </View>
          </Gallery.Item>
        ))}
      </Gallery.Root>
    )
  }

  const maxVotes = Math.max(0, ...view.options.map(option => option.votes ?? 0))

  return (
    <View testID="pollResultList" style={[{gap: RESULT_GAP}]}>
      {view.options.map((option, index) => {
        const votes = option.votes ?? 0
        const share = totalVotes > 0 ? votes / totalVotes : 0
        const percent = i18n.number(share, {
          style: 'percent',
          maximumFractionDigits: 1,
        })
        const isWinner = isClosed && votes === maxVotes && maxVotes > 0
        return (
          <PollResultRow
            key={index}
            index={index}
            option={option}
            share={share}
            percent={percent}
            selected={view.viewerVote === index}
            isWinner={isWinner}
            hasOptionImages={hasOptionImages}
            image={optionImages[index]}
            onOpenImage={openImage}
            onImageError={onImageError}
          />
        )
      })}
    </View>
  )
}
