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

export type AccentThemes = Pick<typeof themes, 'light' | 'dark' | 'dim'>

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

  const generated: AccentThemes = {
    light: buildTheme('light', hue),
    dark: buildTheme('dark', hue),
    dim: buildTheme('dim', hue),
  }
  cache.set(accent, generated)
  return generated
}

/**
 * Returns the swatch color for a preset in the given theme.
 */
export function getAccentSwatch(
  accent: AccentId,
  themeName: ThemeName,
): string {
  return getAccentThemes(accent)[themeName].palette.primary_500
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
