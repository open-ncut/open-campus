import {useCallback, useRef, useState} from 'react'
import {Pressable, View} from 'react-native'
import Animated, {
  FadeInUp,
  FadeOutUp,
  LayoutAnimationConfig,
  LinearTransition,
} from 'react-native-reanimated'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {
  type CommonNavigatorParams,
  type NativeStackScreenProps,
} from '#/lib/routes/types'
import {
  useSetAccentSynced,
  useSetThemePrefs,
  useThemePrefs,
} from '#/state/shell'
import {
  ACCENT_PRESETS,
  type AccentId,
  type Alf,
  atoms as a,
  getAccentSwatch,
  MAX_CUSTOM_FONT_BYTES,
  native,
  useAlf,
  useTheme,
} from '#/alf'
import * as SegmentedControl from '#/components/forms/SegmentedControl'
import {Check_Stroke2_Corner0_Rounded as CheckIcon} from '#/components/icons/Check'
import {ColorPalette_Stroke2_Corner0_Rounded as ColorPaletteIcon} from '#/components/icons/ColorPalette'
import {type Props as SVGIconProps} from '#/components/icons/common'
import {Moon_Stroke2_Corner0_Rounded as MoonIcon} from '#/components/icons/Moon'
import {Phone_Stroke2_Corner0_Rounded as PhoneIcon} from '#/components/icons/Phone'
import {TextSize_Stroke2_Corner0_Rounded as TextSize} from '#/components/icons/TextSize'
import {TitleCase_Stroke2_Corner0_Rounded as Aa} from '#/components/icons/TitleCase'
import * as Layout from '#/components/Layout'
import {Text} from '#/components/Typography'
import {IS_WEB} from '#/env'
import * as SettingsList from './components/SettingsList'

type Props = NativeStackScreenProps<CommonNavigatorParams, 'AppearanceSettings'>
export function AppearanceSettingsScreen({}: Props) {
  const {_} = useLingui()
  const {fonts} = useAlf()
  const t = useTheme()
  const fontInputRef = useRef<HTMLInputElement>(null)

  const {colorMode, darkTheme, accent} = useThemePrefs()
  const {setColorMode, setDarkTheme} = useSetThemePrefs()
  const setAccent = useSetAccentSynced()
  const [customFontWriting, setCustomFontWriting] = useState(false)
  const [customFontWriteFailed, setCustomFontWriteFailed] = useState(false)

  const onChangeAppearance = useCallback(
    (value: 'light' | 'system' | 'dark') => {
      setColorMode(value)
    },
    [setColorMode],
  )

  const onChangeDarkTheme = useCallback(
    (value: 'dim' | 'dark') => {
      setDarkTheme(value)
    },
    [setDarkTheme],
  )

  const onChangeFontFamily = useCallback(
    (value: 'system' | 'theme' | 'customFont') => {
      fonts.setFontFamily(value)
    },
    [fonts],
  )

  const onChangeFontScale = useCallback(
    (value: Alf['fonts']['scale']) => {
      fonts.setFontScale(value)
    },
    [fonts],
  )

  const onPickCustomFont = useCallback(
    async (evt: React.ChangeEvent<HTMLInputElement>) => {
      const file = evt.target.files?.[0]
      evt.target.value = ''
      if (!file) return
      if (file.size === 0 || file.size > MAX_CUSTOM_FONT_BYTES) {
        setCustomFontWriteFailed(true)
        return
      }
      setCustomFontWriting(true)
      try {
        const data = await file.arrayBuffer()
        await fonts.setCustomFont({name: file.name, size: file.size, data})
        setCustomFontWriteFailed(false)
      } catch (e) {
        console.warn(e)
        setCustomFontWriteFailed(true)
      } finally {
        setCustomFontWriting(false)
      }
    },
    [fonts],
  )

  const onClearCustomFont = useCallback(async () => {
    if (customFontWriting) return
    setCustomFontWriting(true)
    try {
      await fonts.clearCustomFont()
      setCustomFontWriteFailed(false)
    } catch (e) {
      console.warn(e)
      setCustomFontWriteFailed(true)
    } finally {
      setCustomFontWriting(false)
    }
  }, [customFontWriting, fonts])

  return (
    <LayoutAnimationConfig skipExiting skipEntering>
      <Layout.Screen testID="preferencesThreadsScreen">
        <Layout.Header.Outer>
          <Layout.Header.BackButton />
          <Layout.Header.Content>
            <Layout.Header.TitleText>
              <Trans>Appearance</Trans>
            </Layout.Header.TitleText>
          </Layout.Header.Content>
          <Layout.Header.Slot />
        </Layout.Header.Outer>
        <Layout.Content>
          <SettingsList.Container>
            <AppearanceToggleButtonGroup
              title={_(msg`Color mode`)}
              icon={PhoneIcon}
              items={[
                {
                  label: _(msg`System`),
                  name: 'system',
                },
                {
                  label: _(msg`Light`),
                  name: 'light',
                },
                {
                  label: _(msg`Dark`),
                  name: 'dark',
                },
              ]}
              value={colorMode}
              onChange={onChangeAppearance}
            />

            {colorMode !== 'light' && (
              <Animated.View
                entering={native(FadeInUp)}
                exiting={native(FadeOutUp)}>
                <AppearanceToggleButtonGroup
                  title={_(msg`Dark theme`)}
                  icon={MoonIcon}
                  items={[
                    {
                      label: _(msg`Dim`),
                      name: 'dim',
                    },
                    {
                      label: _(msg`Dark`),
                      name: 'dark',
                    },
                  ]}
                  value={darkTheme ?? 'dim'}
                  onChange={onChangeDarkTheme}
                />
              </Animated.View>
            )}

            <Animated.View layout={native(LinearTransition)}>
              <SettingsList.Divider />

              <AccentColorGroup accent={accent} onChange={setAccent} />

              <SettingsList.Divider />

              <AppearanceToggleButtonGroup
                title={_(msg`Font`)}
                description={_(
                  msg`For the best experience, we recommend using the theme font.`,
                )}
                icon={Aa}
                items={
                  IS_WEB
                    ? [
                        {
                          label: _(msg`System`),
                          name: 'system',
                        },
                        {
                          label: _(msg`Theme`),
                          name: 'theme',
                        },
                        {
                          label: _(msg`Custom Font`),
                          name: 'customFont',
                        },
                      ]
                    : [
                        {
                          label: _(msg`System`),
                          name: 'system',
                        },
                        {
                          label: _(msg`Theme`),
                          name: 'theme',
                        },
                      ]
                }
                value={fonts.family}
                onChange={onChangeFontFamily}
              />

              {IS_WEB && fonts.family === 'customFont' && (
                <>
                  <input
                    ref={fontInputRef}
                    type="file"
                    accept=".ttf,.otf,.woff,.woff2,font/ttf,font/otf,font/woff,font/woff2"
                    style={a.hidden}
                    onChange={e => void onPickCustomFont(e)}
                    disabled={customFontWriting}
                    aria-disabled={customFontWriting}
                  />
                  <SettingsList.PressableItem
                    disabled={customFontWriting}
                    label={
                      customFontWriting
                        ? _(msg`Saving...`)
                        : customFontWriteFailed
                          ? _(msg`Failed to save font`)
                          : _(msg`Select custom font file`)
                    }
                    onPress={() => fontInputRef.current?.click()}>
                    <SettingsList.ItemText>
                      {customFontWriting
                        ? _(msg`Saving...`)
                        : customFontWriteFailed
                          ? _(msg`Failed to save font`)
                          : _(msg`Select custom font file`)}
                    </SettingsList.ItemText>
                  </SettingsList.PressableItem>
                  {fonts.customFont && (
                    <SettingsList.Item>
                      <Text
                        style={[
                          a.text_sm,
                          t.atoms.text_contrast_medium,
                          a.flex_1,
                        ]}
                        numberOfLines={1}>
                        {fonts.customFont.name}
                      </Text>
                      <SettingsList.BadgeButton
                        label={_(msg`Remove`)}
                        onPress={() => void onClearCustomFont()}
                      />
                    </SettingsList.Item>
                  )}
                </>
              )}

              <AppearanceToggleButtonGroup
                title={_(msg`Font size`)}
                icon={TextSize}
                items={[
                  {
                    label: _(msg`Smaller`),
                    name: '-1',
                  },
                  {
                    label: _(msg`Default`),
                    name: '0',
                  },
                  {
                    label: _(msg`Larger`),
                    name: '1',
                  },
                ]}
                value={fonts.scale}
                onChange={onChangeFontScale}
              />

              {/*{IS_NATIVE && IS_INTERNAL && (
                <>
                  <SettingsList.Divider />
                  <AppIconSettingsListItem />
                </>
              )}*/}
            </Animated.View>
          </SettingsList.Container>
        </Layout.Content>
      </Layout.Screen>
    </LayoutAnimationConfig>
  )
}

export function AppearanceToggleButtonGroup<T extends string>({
  title,
  description,
  icon: Icon,
  items,
  value,
  onChange,
}: {
  title: string
  description?: string
  icon: React.ComponentType<SVGIconProps>
  items: {
    label: string
    name: T
  }[]
  value: T
  onChange: (value: T) => void
}) {
  const t = useTheme()
  return (
    <>
      <SettingsList.Group contentContainerStyle={[a.gap_sm]} iconInset={false}>
        <SettingsList.ItemIcon icon={Icon} />
        <SettingsList.ItemText>{title}</SettingsList.ItemText>
        {description && (
          <Text
            style={[
              a.text_sm,
              a.leading_snug,
              t.atoms.text_contrast_medium,
              a.w_full,
            ]}>
            {description}
          </Text>
        )}
        <SegmentedControl.Root
          type="radio"
          label={title}
          value={value}
          onChange={onChange}>
          {items.map(item => (
            <SegmentedControl.Item
              key={item.name}
              label={item.label}
              value={item.name}>
              <SegmentedControl.ItemText>
                {item.label}
              </SegmentedControl.ItemText>
            </SegmentedControl.Item>
          ))}
        </SegmentedControl.Root>
      </SettingsList.Group>
    </>
  )
}

function AccentColorGroup({
  accent,
  onChange,
}: {
  accent: AccentId
  onChange: (value: AccentId) => void
}) {
  const t = useTheme()
  const {_} = useLingui()
  const labels: Record<AccentId, string> = {
    blue: _(msg`Blue`),
    teal: _(msg`Teal`),
    purple: _(msg`Purple`),
    pink: _(msg`Pink`),
    orange: _(msg`Orange`),
    indigo: _(msg`Indigo`),
  }

  return (
    <SettingsList.Group contentContainerStyle={[a.gap_sm]} iconInset={false}>
      <SettingsList.ItemIcon icon={ColorPaletteIcon} />
      <SettingsList.ItemText>{_(msg`Accent color`)}</SettingsList.ItemText>
      <Text
        style={[
          a.text_sm,
          a.leading_snug,
          t.atoms.text_contrast_medium,
          a.w_full,
        ]}>
        {_(msg`Used for buttons, links and highlights.`)}
      </Text>
      <View style={[a.flex_row, a.gap_md, a.align_center, a.py_xs]}>
        {ACCENT_PRESETS.map(preset => {
          const selected = preset.id === accent
          const color = getAccentSwatch(preset.id, t.name)
          return (
            <Pressable
              key={preset.id}
              accessibilityRole="radio"
              accessibilityState={{selected}}
              accessibilityLabel={labels[preset.id]}
              accessibilityHint={_(msg`Applies this accent color`)}
              onPress={() => onChange(preset.id)}
              style={({pressed}) => [
                {
                  minWidth: 44,
                  minHeight: 44,
                  alignItems: 'center',
                  justifyContent: 'center',
                  opacity: pressed ? 0.7 : 1,
                },
                selected && {
                  borderWidth: 2,
                  borderColor: t.palette.contrast_900,
                  borderRadius: 22,
                },
              ]}>
              <View
                style={{
                  width: 28,
                  height: 28,
                  borderRadius: 14,
                  backgroundColor: color,
                  alignItems: 'center',
                  justifyContent: 'center',
                }}>
                {selected && (
                  <CheckIcon
                    width={16}
                    height={16}
                    fill={t.palette.contrast_0}
                  />
                )}
              </View>
            </Pressable>
          )
        })}
      </View>
      <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
        {labels[accent]}
      </Text>
    </SettingsList.Group>
  )
}
