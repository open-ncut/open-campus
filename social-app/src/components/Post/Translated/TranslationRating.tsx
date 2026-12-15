import {useState} from 'react'
import {Platform, View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {atoms as a, web} from '#/alf'
import {Text} from '#/components/Typography'
import {useAnalytics} from '#/analytics'
import {TranslationThumbIcon} from './icons'
import {useTranslationPalette} from './palette'
import {TranslationButton} from './TranslationButton'

export type TranslationFeedback = 'good' | 'bad'

/**
 * X's post-translation feedback row. The parent remounts this component for
 * each new translation, so the selected rating resets with the text.
 */
export function TranslationRating({
  sourceLanguage,
  targetLanguage,
  possibleSourceLanguages,
  hasEmbed = false,
}: {
  sourceLanguage: string | null
  targetLanguage: string
  possibleSourceLanguages?: string[]
  /**
   * The embed wrapper adds part of the gap below, so the rating row only needs
   * a smaller bottom margin when an embed follows it.
   */
  hasEmbed?: boolean
}) {
  const {t: l} = useLingui()
  const palette = useTranslationPalette()
  const ax = useAnalytics()
  const [rating, setRating] = useState<TranslationFeedback | null>(null)

  const handleRate = (value: TranslationFeedback) => {
    const next = rating === value ? null : value
    setRating(next)
    if (next) {
      ax.metric('translate:feedback', {
        os: Platform.OS,
        rating: next,
        possibleSourceLanguages,
        expectedTargetLanguage: targetLanguage,
        sourceLanguage,
      })
    }
  }

  return (
    <View
      testID="translationRating"
      style={[
        a.flex_row,
        a.align_center,
        a.flex_wrap,
        {marginTop: 16, marginBottom: hasEmbed ? 4 : 12},
      ]}>
      <Text style={[a.text_md, {lineHeight: 20, color: palette.muted}]}>
        <Trans>Rate this translation:</Trans>
      </Text>
      <View style={[a.flex_row, a.align_center, {marginLeft: 4}]}>
        <TranslationButton
          label={l`Good translation`}
          onPress={() => handleRate('good')}
          pressed={rating === 'good'}
          testID="rateTranslationGood"
          style={{width: 24, height: 24}}
          hoverStyle={web({backgroundColor: palette.hover})}>
          <TranslationThumbIcon
            direction="up"
            size={17}
            color={rating === 'good' ? palette.accent : palette.muted}
            filled={rating === 'good'}
          />
        </TranslationButton>
        <TranslationButton
          label={l`Bad translation`}
          onPress={() => handleRate('bad')}
          pressed={rating === 'bad'}
          testID="rateTranslationBad"
          style={{width: 24, height: 24, marginLeft: 2}}
          hoverStyle={web({backgroundColor: palette.hover})}>
          <TranslationThumbIcon
            direction="down"
            size={17}
            color={rating === 'bad' ? palette.accent : palette.muted}
            filled={rating === 'bad'}
          />
        </TranslationButton>
      </View>
    </View>
  )
}
