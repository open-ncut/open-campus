import {useTheme} from '#/alf'

/**
 * X's translation surface uses its own accent and secondary text palette
 * instead of the surrounding app theme, so the feature reads like the X
 * translation UI in light, dim, and lights-out modes.
 */
export type TranslationPalette = {
  accent: string
  muted: string
  hover: string
}

const LIGHT: TranslationPalette = {
  accent: '#1D9BF0',
  muted: '#536471',
  hover: 'rgba(15, 20, 25, 0.08)',
}

const DIM: TranslationPalette = {
  accent: '#1D9BF0',
  muted: '#8B98A5',
  hover: 'rgba(231, 233, 234, 0.08)',
}

const DARK: TranslationPalette = {
  accent: '#1D9BF0',
  muted: '#71767B',
  hover: 'rgba(231, 233, 234, 0.08)',
}

export function useTranslationPalette(): TranslationPalette {
  const theme = useTheme()
  if (theme.name === 'light') return LIGHT
  if (theme.name === 'dim') return DIM
  return DARK
}
