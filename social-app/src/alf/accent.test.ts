import {describe, expect, it} from '@jest/globals'

import {getAccentGradientValues, getAccentThemes} from './accent'
import {
  ACCENT_IDS,
  ACCENT_PRESETS,
  DEFAULT_ACCENT,
  resolveAccent,
} from './accentPresets'
import {contrastRatio} from './util/colorGeneration'

const MODES = ['light', 'dark', 'dim'] as const

const PRIMARY_STEPS = [
  'primary_25',
  'primary_50',
  'primary_100',
  'primary_200',
  'primary_300',
  'primary_400',
  'primary_500',
  'primary_600',
  'primary_700',
  'primary_800',
  'primary_900',
  'primary_950',
  'primary_975',
] as const

describe('accent themes', () => {
  it('has one preset per id', () => {
    expect(ACCENT_PRESETS.map(preset => preset.id)).toEqual([...ACCENT_IDS])
  })

  it('falls back to the default preset for unknown values', () => {
    expect(resolveAccent(undefined)).toBe(DEFAULT_ACCENT)
    expect(resolveAccent('mystery')).toBe(DEFAULT_ACCENT)
    expect(resolveAccent('teal')).toBe('teal')
  })

  it('fills every primary step for every preset and mode', () => {
    for (const id of ACCENT_IDS) {
      const themes = getAccentThemes(id)
      expect(themes.lightPalette).toBe(themes.light.palette)
      expect(themes.darkPalette).toBe(themes.dark.palette)
      expect(themes.dimPalette).toBe(themes.dim.palette)
      for (const mode of MODES) {
        for (const step of PRIMARY_STEPS) {
          expect(themes[mode].palette[step]).toMatch(/^#[0-9a-f]{6}$/i)
        }
      }
    }
  })

  it('keeps button and link contrast close to the default blue', () => {
    const blue = getAccentThemes('blue')

    for (const id of ACCENT_IDS) {
      const themes = getAccentThemes(id)
      expect(themes.lightPalette).toBe(themes.light.palette)
      expect(themes.darkPalette).toBe(themes.dark.palette)
      expect(themes.dimPalette).toBe(themes.dim.palette)
      for (const mode of MODES) {
        const palette = themes[mode].palette
        const base = blue[mode].palette

        const button = contrastRatio(palette.primary_500, palette.contrast_0)!
        const baseButton = contrastRatio(base.primary_500, base.contrast_0)!
        expect(Math.abs(button - baseButton)).toBeLessThanOrEqual(0.1)
        expect(button).toBeGreaterThanOrEqual(3.9)

        const linkColor =
          mode === 'light' ? palette.primary_500 : palette.primary_600
        const baseLinkColor =
          mode === 'light' ? base.primary_500 : base.primary_600
        const link = contrastRatio(linkColor, palette.contrast_0)!
        const baseLink = contrastRatio(baseLinkColor, base.contrast_0)!
        expect(Math.abs(link - baseLink)).toBeLessThanOrEqual(0.1)
        expect(link).toBeGreaterThanOrEqual(4.4)
      }
    }
  })

  it('generates different hues for different presets', () => {
    const swatches = new Set(
      ACCENT_IDS.map(id => getAccentThemes(id).light.palette.primary_500),
    )
    expect(swatches.size).toBe(ACCENT_IDS.length)
  })

  it('derives dynamic primary and sky gradients matching the active accent', () => {
    const orange = getAccentThemes('orange')
    const blue = getAccentThemes('blue')

    const orangePrimaryLight = getAccentGradientValues(orange.light, 'primary')
    const orangePrimaryDark = getAccentGradientValues(orange.dark, 'primary')
    const orangeSkyLight = getAccentGradientValues(orange.light, 'sky')
    const blueSkyLight = getAccentGradientValues(blue.light, 'sky')

    expect(orangePrimaryLight).toHaveLength(4)
    expect(orangePrimaryLight[1][1]).toBe(orange.light.palette.primary_500)
    expect(orangePrimaryDark[0][1]).toBe(orange.dark.palette.primary_400)
    expect(orangePrimaryDark[3][1]).toBe(orange.dark.palette.primary_700)
    expect(orangeSkyLight[0][1]).toBe(orange.light.palette.primary_500)
    expect(orangeSkyLight[0][1]).not.toBe(blueSkyLight[0][1])
  })
})
