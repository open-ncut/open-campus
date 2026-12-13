import {
  createTheme,
  type Palette,
  type Theme,
  type ThemeName,
} from '@bsky.app/alf'

import {themes} from '#/alf/themes'
import {hexToRgb, relativeLuminance} from '#/alf/util/colorGeneration'
import {hexToOklch, oklchForLuminance} from '#/alf/util/oklch'
import {ACCENT_PRESETS, type AccentId, DEFAULT_ACCENT} from './accentPresets'

type AccentThemes = typeof themes

const PRIMARY_STEPS = [
  '25',
  '50',
  '100',
  '200',
  '300',
  '400',
  '500',
  '600',
  '700',
  '800',
  '900',
  '950',
  '975',
] as const

type PrimaryKey = `primary_${(typeof PRIMARY_STEPS)[number]}`

const HUES = new Map<AccentId, number>()
for (const preset of ACCENT_PRESETS) {
  const oklch = hexToOklch(preset.anchor)
  if (oklch) HUES.set(preset.id, oklch.h)
}

const cache = new Map<AccentId, AccentThemes>()

/**
 * Builds light/dark/dim themes for a preset.
 *
 * Only the `primary_*` scale changes. Each step keeps the WCAG relative
 * luminance of the default blue step and swaps the hue, so button/link
 * contrast stays exactly where the design already put it.
 */
export function getAccentThemes(accent: AccentId): AccentThemes {
  const cached = cache.get(accent)
  if (cached) return cached

  const hue = HUES.get(accent) ?? HUES.get(DEFAULT_ACCENT)
  if (hue == null) return themes

  const light = buildTheme('light', hue)
  const dark = buildTheme('dark', hue)
  const dim = buildTheme('dim', hue)
  const generated: AccentThemes = {
    lightPalette: light.palette,
    darkPalette: dark.palette,
    dimPalette: dim.palette,
    light,
    dark,
    dim,
  }
  cache.set(accent, generated)
  return generated
}

export function getAccentSwatch(
  accent: AccentId,
  themeName: ThemeName,
): string {
  return getAccentThemes(accent)[themeName].palette.primary_500
}

export function getAccentGradientValues(
  theme: Pick<Theme, 'scheme' | 'palette'>,
  kind: 'primary' | 'sky',
): readonly (readonly [number, string])[] {
  const mid = theme.palette.primary_500
  const deep =
    (theme.scheme === 'dark'
      ? theme.palette.primary_400
      : theme.palette.primary_600) ?? mid
  const bright =
    (theme.scheme === 'dark'
      ? theme.palette.primary_700
      : theme.palette.primary_300) ?? mid

  if (kind === 'sky') {
    return [
      [0, mid],
      [1, bright],
    ]
  }
  return [
    [0, deep],
    [0.4, mid],
    [0.6, mid],
    [1, bright],
  ]
}

function buildTheme(name: ThemeName, hue: number): Theme {
  const base = themes[name]
  const palette: Palette = {...base.palette}

  for (const step of PRIMARY_STEPS) {
    const key: PrimaryKey = `primary_${step}`
    const hex = base.palette[key]
    const oklch = hexToOklch(hex)
    const rgb = hexToRgb(hex)
    if (!oklch || !rgb) continue

    palette[key] = oklchForLuminance(relativeLuminance(rgb), hue, oklch.c)
  }

  return createTheme({
    scheme: base.scheme,
    name,
    palette,
    options: name === 'light' ? undefined : {shadowOpacity: 0.4},
  })
}
