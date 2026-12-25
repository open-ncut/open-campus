import {type ReactNode} from 'react'
import {type StyleProp, View, type ViewStyle} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {languageName} from '#/locale/helpers'
import {code3ToCode2,codeToLanguageName} from '#/locale/languageMapHelpers'
import {LANGUAGES} from '#/locale/languagesData'
import {atoms as a, useTheme, web} from '#/alf'
import {Button} from '#/components/Button'
import {TimesLarge_Stroke2_Corner0_Rounded as XIcon} from '#/components/icons/Times'
import {Warning_Stroke2_Corner0_Rounded as WarningIcon} from '#/components/icons/Warning'
import {Loader} from '#/components/Loader'
import * as Select from '#/components/Select'
import {Text} from '#/components/Typography'
import {TranslationGearIcon, TranslationSlashIcon} from './icons'
import {type TranslationPalette, useTranslationPalette} from './palette'
import {
  TRANSLATION_CONTROL_HIT_SLOP,
  TranslationButton,
} from './TranslationButton'

const HEADER_LINE_HEIGHT = 20
const ICON_SIZE = 16

const headerText = [a.text_md, {lineHeight: HEADER_LINE_HEIGHT}] as const

function HeaderRow({children, testID}: {children: ReactNode; testID?: string}) {
  return (
    <View
      testID={testID ?? 'translationHeader'}
      style={[a.flex_row, a.align_center, a.flex_wrap, a.mb_xs]}>
      {children}
    </View>
  )
}

function HeaderIcon({
  palette,
  children,
}: {
  palette: TranslationPalette
  children?: ReactNode
}) {
  return (
    <View
      style={[
        {
          width: ICON_SIZE,
          height: HEADER_LINE_HEIGHT,
          marginLeft: -1,
          marginRight: 6,
        },
        a.align_center,
        a.justify_center,
      ]}>
      {children ?? (
        <TranslationSlashIcon size={ICON_SIZE} color={palette.muted} />
      )}
    </View>
  )
}

function InlineActionLink({
  label,
  onPress,
  palette,
  testID,
  style,
  children,
}: {
  label: string
  onPress: () => void
  palette: TranslationPalette
  testID?: string
  style?: StyleProp<ViewStyle>
  children: ReactNode
}) {
  return (
    <TranslationButton
      label={label}
      onPress={onPress}
      testID={testID}
      style={style}
      hoverStyle={web({
        textDecorationLine: 'underline',
        textDecorationColor: palette.accent,
      })}>
      {children}
    </TranslationButton>
  )
}

export function TranslationIdleHeader({
  onTranslate,
  onSelectLanguage,
  targetLanguage,
}: {
  onTranslate: () => void
  onSelectLanguage: (language: string) => void
  targetLanguage: string
}) {
  const {t: l} = useLingui()
  const palette = useTranslationPalette()

  return (
    <HeaderRow testID="translationShowHeader">
      <HeaderIcon palette={palette} />
      <InlineActionLink
        label={l`Show translation`}
        onPress={onTranslate}
        palette={palette}
        testID="showTranslationButton">
        <Text style={[...headerText, {color: palette.accent}]}>
          <Trans>Show translation</Trans>
        </Text>
      </InlineActionLink>
      <TranslationSettingsMenu
        palette={palette}
        targetLanguage={targetLanguage}
        onSelectLanguage={onSelectLanguage}
      />
    </HeaderRow>
  )
}

export function TranslationLoadingHeader() {
  const palette = useTranslationPalette()
  return (
    <HeaderRow testID="translationLoadingHeader">
      <HeaderIcon palette={palette} />
      <Text style={[...headerText, {color: palette.muted}]}>
        <Trans>Translating</Trans>
      </Text>
      <View style={{marginLeft: 6}}>
        <Loader size="xs" fill={palette.muted} />
      </View>
    </HeaderRow>
  )
}

export function TranslationSuccessHeader({
  sourceLanguage,
  onShowOriginal,
  onSelectLanguage,
  targetLanguage,
}: {
  sourceLanguage: string | null
  onShowOriginal: () => void
  onSelectLanguage: (language: string) => void
  targetLanguage: string
}) {
  const {i18n, t: l} = useLingui()
  const palette = useTranslationPalette()
  const language = sourceLanguage
    ? codeToLanguageName(
        sourceLanguage.split('-')[0].toLowerCase(),
        i18n.locale,
      )
    : undefined

  return (
    <HeaderRow testID="translationResultHeader">
      <HeaderIcon palette={palette} />
      <Text style={[...headerText, {color: palette.muted}]}>
        {language ? (
          <Trans>Translated from {language}</Trans>
        ) : (
          <Trans>Translated</Trans>
        )}
      </Text>
      <InlineActionLink
        label={l`Show original`}
        onPress={onShowOriginal}
        palette={palette}
        testID="showOriginalButton"
        style={{marginLeft: 4}}>
        <Text style={[...headerText, {color: palette.accent}]}>
          <Trans>Show original</Trans>
        </Text>
      </InlineActionLink>
      <TranslationSettingsMenu
        palette={palette}
        targetLanguage={targetLanguage}
        onSelectLanguage={onSelectLanguage}
      />
    </HeaderRow>
  )
}

export function TranslationErrorRow({
  message,
  onRetry,
  onDismiss,
}: {
  message: string
  onRetry: () => void
  onDismiss: () => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const palette = useTranslationPalette()

  return (
    <View
      testID="translationError"
      style={[a.flex_row, a.align_center, a.flex_wrap, a.mb_xs]}>
      <View style={{marginRight: 6}}>
        <WarningIcon size="sm" fill={palette.muted} />
      </View>
      <Text
        style={[
          ...headerText,
          a.flex_1,
          a.font_normal,
          {color: t.atoms.text.color, minWidth: 120},
        ]}>
        {message}
      </Text>
      <InlineActionLink
        label={l`Retry`}
        onPress={onRetry}
        palette={palette}
        testID="retryTranslationButton"
        style={{marginLeft: 8}}>
        <Text style={[...headerText, {color: palette.accent}]}>
          <Trans>Retry</Trans>
        </Text>
      </InlineActionLink>
      <TranslationButton
        label={l`Hide translation`}
        onPress={onDismiss}
        testID="dismissTranslationError"
        hitSlop={TRANSLATION_CONTROL_HIT_SLOP}
        style={{marginLeft: 4, width: 24, height: 24, justifyContent: 'center'}}
        hoverStyle={{opacity: 0.7}}>
        <XIcon size="sm" fill={palette.muted} />
      </TranslationButton>
    </View>
  )
}

function languageOptionValue(language: string): string {
  const base = language.split('-')[0].toLowerCase()
  return code3ToCode2(base) || base
}

function TranslationSettingsMenu({
  palette,
  targetLanguage,
  onSelectLanguage,
}: {
  palette: TranslationPalette
  targetLanguage: string
  onSelectLanguage: (language: string) => void
}) {
  const {i18n, t: l} = useLingui()
  const appLanguage = i18n.locale
  const selected = languageOptionValue(targetLanguage)
  const seenCodes = new Set<string>()
  const seenLabels = new Set<string>()
  const options = LANGUAGES.filter(language => {
    if (!language.code2 || seenCodes.has(language.code2)) return false
    seenCodes.add(language.code2)
    const label = languageName(language, appLanguage)
    if (seenLabels.has(label)) return false
    seenLabels.add(label)
    return true
  })
  if (!seenCodes.has(selected)) {
    options.push({code2: selected, code3: selected, name: selected})
  }
  const items = options
    .sort((a, b) => {
      if (a.code2 === selected) return -1
      if (b.code2 === selected) return 1
      return languageName(a, appLanguage).localeCompare(
        languageName(b, appLanguage),
        appLanguage,
      )
    })
    .map(language => ({
      label: languageName(language, appLanguage),
      value: language.code2,
    }))

  function handleChange(language: string) {
    if (language !== selected) {
      onSelectLanguage(language)
    }
  }

  return (
    <Select.Root value={selected} onValueChange={handleChange}>
      <Select.Trigger label={l`Translation settings`}>
        {({props}) => (
          <Button
            label={l`Translation settings`}
            {...props}
            hitSlop={TRANSLATION_CONTROL_HIT_SLOP}
            testID="translationSettingsButton"
            style={[
              {
                width: 20,
                height: HEADER_LINE_HEIGHT,
                marginLeft: 4,
                borderRadius: 10,
              },
            ]}
            hoverStyle={{backgroundColor: palette.hover}}>
            <TranslationGearIcon size={ICON_SIZE} color={palette.muted} />
          </Button>
        )}
      </Select.Trigger>
      <Select.Content
        label={l`Translate to`}
        renderItem={({label, value}) => (
          <Select.Item value={value} label={label}>
            <Select.ItemIndicator />
            <Select.ItemText>{label}</Select.ItemText>
          </Select.Item>
        )}
        items={items}
      />
    </Select.Root>
  )
}
