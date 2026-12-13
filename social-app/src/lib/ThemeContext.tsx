import {type ReactNode} from 'react'
import {createContext, useContext, useMemo} from 'react'
import {type TextStyle, type ViewStyle} from 'react-native'
import {type ThemeName} from '@bsky.app/alf'

import {useAlf} from '#/alf'
import {colors} from './styles'
import {darkTheme, defaultTheme, dimTheme} from './themes'

export type ColorScheme = 'light' | 'dark'

export type PaletteColorName =
  'default' | 'primary' | 'secondary' | 'inverted' | 'error'
export type PaletteColor = {
  background: string
  backgroundLight: string
  text: string
  textLight: string
  textInverted: string
  link: string
  border: string
  [k: string]: string
}
export type Palette = Record<PaletteColorName, PaletteColor>

export type ShapeName = 'button' | 'bigButton' | 'smallButton'
export type Shapes = Record<ShapeName, ViewStyle>

/**
 * @deprecated use typography atoms from `#/alf`
 */
export type TypographyVariant =
  | '2xl-thin'
  | '2xl'
  | '2xl-medium'
  | '2xl-bold'
  | '2xl-heavy'
  | 'xl-thin'
  | 'xl'
  | 'xl-medium'
  | 'xl-bold'
  | 'xl-heavy'
  | 'lg-thin'
  | 'lg'
  | 'lg-medium'
  | 'lg-bold'
  | 'lg-heavy'
  | 'md-thin'
  | 'md'
  | 'md-medium'
  | 'md-bold'
  | 'md-heavy'
  | 'sm-thin'
  | 'sm'
  | 'sm-medium'
  | 'sm-bold'
  | 'sm-heavy'
  | 'xs-thin'
  | 'xs'
  | 'xs-medium'
  | 'xs-bold'
  | 'xs-heavy'
  | 'title-2xl'
  | 'title-xl'
  | 'title-lg'
  | 'title'
  | 'title-sm'
  | 'post-text-lg'
  | 'post-text'
  | 'button'
  | 'button-lg'
  | 'mono'
export type Typography = Record<TypographyVariant, TextStyle>

export interface Theme {
  colorScheme: ColorScheme
  palette: Palette
  shapes: Shapes
  typography: Typography
}

export interface ThemeProviderProps {
  children?: ReactNode
  theme: ThemeName
}

export const ThemeContext = createContext<Theme>(defaultTheme)
ThemeContext.displayName = 'ThemeContext'

export const useTheme = () => useContext(ThemeContext)

function getTheme(theme: ThemeName, alfThemes: ReturnType<typeof useAlf>['themes']): Theme {
  const base =
    theme === 'dim' ? dimTheme : theme === 'dark' ? darkTheme : defaultTheme
  const activeTheme = alfThemes[theme] ?? alfThemes.light
  const activePal = activeTheme.palette
  const lightPal = alfThemes.light.palette
  const darkPal = alfThemes.dark.palette
  const linkColor = activeTheme.atoms.text_link.color

  return {
    ...base,
    palette: {
      ...base.palette,
      default: {
        ...base.palette.default,
        link: linkColor,
      },
      primary: {
        ...base.palette.primary,
        background: lightPal.primary_500,
        backgroundLight: lightPal.primary_400,
        text: colors.white,
        textLight: lightPal.primary_100,
        textInverted:
          theme === 'light' ? lightPal.primary_500 : activePal.primary_600,
        link: lightPal.primary_100,
        border: lightPal.primary_600,
      },
      inverted: {
        ...base.palette.inverted,
        link: theme === 'light' ? darkPal.primary_600 : lightPal.primary_500,
      },
    },
  }
}

export const ThemeProvider: React.FC<ThemeProviderProps> = ({
  theme,
  children,
}) => {
  const {themes: alfThemes} = useAlf()
  const themeValue = useMemo(
    () => getTheme(theme, alfThemes),
    [theme, alfThemes],
  )

  return (
    <ThemeContext.Provider value={themeValue}>{children}</ThemeContext.Provider>
  )
}
