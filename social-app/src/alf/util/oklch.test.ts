import {describe, expect, it} from '@jest/globals'

import {hexToRgb} from './colorGeneration'
import {hexToOklch, maxChroma, oklchToHex} from './oklch'

function expectSameColor(actual: string, expected: string) {
  const a = hexToRgb(actual)
  const b = hexToRgb(expected)
  expect(a).not.toBeNull()
  expect(b).not.toBeNull()
  expect(Math.abs(a!.r - b!.r)).toBeLessThanOrEqual(1)
  expect(Math.abs(a!.g - b!.g)).toBeLessThanOrEqual(1)
  expect(Math.abs(a!.b - b!.b)).toBeLessThanOrEqual(1)
}

describe('oklch', () => {
  it('round-trips sRGB colors through OKLCH', () => {
    const colors = [
      '#006AFF',
      '#0F73FF',
      '#0D9488',
      '#7C3AED',
      '#EC4899',
      '#F97316',
      '#4F46E5',
      '#FFFFFF',
      '#000000',
    ]
    for (const hex of colors) {
      const oklch = hexToOklch(hex)
      expect(oklch).not.toBeNull()
      expectSameColor(oklchToHex(oklch!), hex)
    }
  })

  it('returns null for invalid hex', () => {
    expect(hexToOklch('not-a-color')).toBeNull()
  })

  it('maps white and black to the lightness extremes', () => {
    expect(hexToOklch('#FFFFFF')!.l).toBeCloseTo(1, 2)
    expect(hexToOklch('#000000')!.l).toBeCloseTo(0, 2)
  })

  it('finds a positive and bounded gamut chroma', () => {
    const chroma = maxChroma(0.7, 30)
    expect(chroma).toBeGreaterThan(0)
    expect(chroma).toBeLessThan(0.5)
  })

  it('clamps out-of-gamut chroma to a valid hex', () => {
    expect(oklchToHex({l: 0.7, c: 0.5, h: 30})).toMatch(/^#[0-9a-f]{6}$/i)
  })
})
