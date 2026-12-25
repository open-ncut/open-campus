import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {HITSLOP_30} from '#/lib/constants'
import {useTranslate} from '#/lib/translation'
import {codeToLanguageName} from '#/locale/languageMapHelpers'
import {useLanguagePrefs} from '#/state/preferences'
import {atoms as a, native, useTheme, web} from '#/alf'
import {Button} from '#/components/Button'
import {ArrowRight_Stroke2_Corner0_Rounded as ArrowRightIcon} from '#/components/icons/Arrow'
import {TimesLarge_Stroke2_Corner0_Rounded as XIcon} from '#/components/icons/Times'
import {Warning_Stroke2_Corner0_Rounded as WarningIcon} from '#/components/icons/Warning'
import {createStaticClick, Link} from '#/components/Link'
import {Loader} from '#/components/Loader'
import {Text} from '#/components/Typography'
import {type chat} from '#/lexicons'
import {MESSAGE_BUBBLE_MAX_WIDTH} from './util'

const X_ICON_OFFSET = 16

export function TranslatedMessage({
  message,
  isFromSelf,
  isGroupChat,
  hasReactions,
}: {
  message: chat.bsky.convo.defs.MessageView
  isFromSelf: boolean
  isGroupChat: boolean
  hasReactions: boolean
}) {
  const t = useTheme()
  const {i18n, t: l} = useLingui()
  const langPrefs = useLanguagePrefs()
  const {clearTranslation, translate, translationState} = useTranslate({
    key: `dm:${message.id}`,
  })

  if (translationState.status === 'idle') {
    return null
  }

  const containerStyle = [
    hasReactions ? a.mt_xl : a.mt_xs,
    !isFromSelf && isGroupChat && a.ml_sm,
    isFromSelf ? a.self_end : a.self_start,
    {maxWidth: MESSAGE_BUBBLE_MAX_WIDTH},
  ]

  if (translationState.status === 'loading') {
    return (
      <View style={[...containerStyle, a.flex_row, a.align_center, a.gap_xs]}>
        <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
          <Trans>Translating</Trans>
        </Text>
        <Loader size="xs" fill={t.atoms.text_contrast_medium.color} />
      </View>
    )
  }

  if (translationState.status === 'error') {
    return (
      <View
        style={[
          ...containerStyle,
          a.py_xs,
          a.px_md,
          a.border,
          a.rounded_lg,
          a.gap_2xs,
          t.atoms.border_contrast_high,
        ]}>
        <View
          style={[
            a.flex_row,
            a.align_start,
            a.gap_xs,
            {paddingRight: X_ICON_OFFSET},
          ]}>
          <WarningIcon size="sm" fill={t.atoms.text_contrast_medium.color} />
          <Text
            style={[
              a.flex_1,
              a.text_xs,
              a.leading_snug,
              t.atoms.text_contrast_high,
            ]}>
            {translationState.message}
          </Text>
          <Button
            label={l`Hide translation`}
            hitSlop={HITSLOP_30}
            hoverStyle={native({opacity: 0.5})}
            style={[a.absolute, a.z_10, {top: 0, right: 0}]}
            onPress={clearTranslation}>
            <XIcon size="sm" fill={t.atoms.text_contrast_medium.color} />
          </Button>
        </View>
        <View style={[a.flex_row, a.align_center]}>
          <Link
            {...createStaticClick(() => {
              void translate({
                text: message.text,
                expectedTargetLanguage: langPrefs.primaryLanguage,
              })
            })}
            label={l`Retry`}
            hoverStyle={[
              native({opacity: 0.5}),
              web([
                a.underline,
                {textDecorationColor: t.atoms.text_link.color},
              ]),
            ]}
            hitSlop={HITSLOP_30}>
            <Text
              style={[
                a.text_xs,
                a.font_medium,
                a.leading_snug,
                t.atoms.text_link,
              ]}>
              <Trans>Retry</Trans>
            </Text>
          </Link>
        </View>
      </View>
    )
  }

  const langName = translationState.sourceLanguage
    ? codeToLanguageName(translationState.sourceLanguage, i18n.locale)
    : undefined

  return (
    <View
      style={[
        ...containerStyle,
        a.py_xs,
        a.px_md,
        a.border,
        a.rounded_lg,
        a.gap_2xs,
        t.atoms.border_contrast_low,
        t.atoms.bg_contrast_25,
      ]}>
      <View
        style={[
          a.flex_row,
          a.align_center,
          a.flex_wrap,
          {paddingRight: X_ICON_OFFSET},
        ]}>
        {langName ? (
          <>
            <Text
              style={[a.text_xs, a.leading_snug, t.atoms.text_contrast_medium]}>
              {langName}{' '}
            </Text>
            <ArrowRightIcon
              size="xs"
              fill={t.atoms.text_contrast_medium.color}
            />
            <Text
              style={[a.text_xs, a.leading_snug, t.atoms.text_contrast_medium]}>
              {' '}
              {codeToLanguageName(langPrefs.primaryLanguage, i18n.locale)}
            </Text>
          </>
        ) : (
          <Text
            style={[a.text_xs, a.leading_snug, t.atoms.text_contrast_medium]}>
            <Trans>Translated</Trans>
          </Text>
        )}
        <Button
          label={l`Hide translation`}
          hitSlop={HITSLOP_30}
          hoverStyle={native({opacity: 0.5})}
          style={[a.absolute, a.z_10, {top: 0, right: 0}]}
          onPress={clearTranslation}>
          <XIcon size="sm" fill={t.atoms.text_contrast_medium.color} />
        </Button>
      </View>
      <Text emoji selectable style={[a.text_sm, a.leading_snug]}>
        {translationState.translatedText}
      </Text>
    </View>
  )
}
