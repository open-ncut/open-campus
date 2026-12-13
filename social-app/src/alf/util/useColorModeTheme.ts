import {useLayoutEffect} from 'react'
import {type ColorSchemeName, useColorScheme} from 'react-native'
import {type ThemeName} from '@bsky.app/alf'

import {useThemePrefs} from '#/state/shell'
import {getAccentThemes} from '#/alf/accent'
import {type AccentId, DEFAULT_ACCENT} from '#/alf/accentPresets'
import {dark, dim, light} from '#/alf/themes'
import {IS_WEB} from '#/env'

export function useColorModeTheme(): ThemeName {
  const theme = useThemeName()
  const {accent, colorMode, darkTheme} = useThemePrefs()

  useLayoutEffect(() => {
    updateDocument(theme, accent, colorMode, darkTheme)
  }, [theme, accent, colorMode, darkTheme])

  return theme
}

export function useThemeName(): ThemeName {
  const colorScheme = useColorScheme()
  const {colorMode, darkTheme} = useThemePrefs()

  return getThemeName(colorScheme, colorMode, darkTheme)
}

function getThemeName(
  colorScheme: ColorSchemeName | null | undefined,
  colorMode: 'system' | 'light' | 'dark',
  darkTheme?: ThemeName,
) {
  if (
    (colorMode === 'system' && colorScheme === 'light') ||
    colorMode === 'light'
  ) {
    return 'light'
  } else {
    return darkTheme ?? 'dim'
  }
}

function updateDocument(
  theme: ThemeName,
  accent: AccentId,
  colorMode: 'system' | 'light' | 'dark',
  darkTheme?: ThemeName,
) {
  if (IS_WEB && typeof window !== 'undefined') {
    const html = window.document.documentElement
    const meta = window.document.querySelector('meta[name="theme-color"]')

    // Remove any override classes so the default (system + dim) falls back
    // purely to CSS `@media (prefers-color-scheme: dark)`.
    html.classList.remove('theme--light', 'theme--dark', 'theme--dim')

    const isDefaultSystem =
      colorMode === 'system' && (darkTheme ?? 'dim') === 'dim'

    if (colorMode !== 'system') {
      html.classList.add(`theme--${theme}`)
    } else if (!isDefaultSystem && theme === 'dark') {
      html.classList.add('theme--dark')
    }

    // set the browser chrome and CSS variables to the accent
    const activeAccentTheme = getAccentThemes(accent)[theme]
    const accentColor = activeAccentTheme.palette.primary_500
    const accentLinkColor = activeAccentTheme.atoms.text_link.color
    meta?.setAttribute('content', accentColor)
    html.style.setProperty('--accent', accentColor)
    html.style.setProperty('--accent-link', accentLinkColor)

    try {
      if (isDefaultSystem) {
        window.localStorage.removeItem('ALF_THEME')
      } else if (colorMode === 'system') {
        window.localStorage.setItem('ALF_THEME', 'system-dark')
      } else {
        window.localStorage.setItem('ALF_THEME', theme)
      }

      if (accent === DEFAULT_ACCENT) {
        window.localStorage.removeItem('ALF_ACCENT_COLOR')
      } else {
        window.localStorage.setItem('ALF_ACCENT_COLOR', accentColor)
      }
    } catch {
      // Ignore storage errors (e.g. private mode).
    }
  }
}

export function getThemeColor(theme: ThemeName, accent: AccentId): string {
  return getAccentThemes(accent)[theme].palette.primary_500
}

export function getBackgroundColor(theme: ThemeName): string {
  switch (theme) {
    case 'light':
      return light.atoms.bg.backgroundColor
    case 'dark':
      return dark.atoms.bg.backgroundColor
    case 'dim':
      return dim.atoms.bg.backgroundColor
  }
}
