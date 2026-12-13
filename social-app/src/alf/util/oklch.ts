import {hexToRgb, relativeLuminance, rgbToHex} from './colorGeneration'

/**
 * A color in OKLCH space.
 *
 * - `l` is perceptual lightness, 0–1
 * - `c` is chroma, 0–~0.4
 * - `h` is hue in degrees, 0–360
 *
 * @see https://bottosson.github.io/posts/oklab/
 */
export type Oklch = {l: number; c: number; h: number}

const RAD = Math.PI / 180
const GAMUT_EPSILON = 0.0001

export function hexToOklch(hex: string): Oklch | null {
  const rgb = hexToRgb(hex)
  if (!rgb) return null

  const [l, a, b] = linearSrgbToOklab(
    srgbToLinear(rgb.r / 255),
    srgbToLinear(rgb.g / 255),
    srgbToLinear(rgb.b / 255),
  )
  const c = Math.sqrt(a * a + b * b)
  const h = (Math.atan2(b, a) / RAD + 360) % 360

  return {l, c, h}
}

export function oklchToHex(color: Oklch): string {
  const l = clamp(color.l, 0, 1)
  const h = ((color.h % 360) + 360) % 360
  const c = clamp(color.c, 0, maxChroma(l, h))

  const [r, g, b] = oklabToLinearSrgb(
    l,
    c * Math.cos(h * RAD),
    c * Math.sin(h * RAD),
  )

  return rgbToHex(
    linearToSrgb(r) * 255,
    linearToSrgb(g) * 255,
    linearToSrgb(b) * 255,
  )
}

/**
 * Finds the color at `hue` whose WCAG relative luminance matches
 * `targetLuminance`, keeping chroma inside sRGB.
 *
 * Matching luminance instead of OKLab lightness keeps contrast ratios stable
 * across hues (yellow at the same OKLab lightness is much brighter than blue).
 */
export function oklchForLuminance(
  targetLuminance: number,
  h: number,
  chroma: number,
): string {
  let low = 0
  let high = 1
  let best = oklchToHex({l: 0, c: chroma, h})

  for (let i = 0; i < 20; i++) {
    const l = (low + high) / 2
    const color = oklchToHex({l, c: chroma, h})
    const rgb = hexToRgb(color)
    if (!rgb) break

    best = color
    if (relativeLuminance(rgb) < targetLuminance) {
      low = l
    } else {
      high = l
    }
  }

  return best
}

/**
 * Largest chroma that stays inside sRGB for a given lightness and hue.
 *
 * Keeps generated palettes from clipping individual channels, which would
 * shift lightness and break contrast guarantees.
 */
export function maxChroma(l: number, h: number): number {
  if (l <= 0 || l >= 1) return 0

  let low = 0
  let high = 0.5
  for (let i = 0; i < 24; i++) {
    const mid = (low + high) / 2
    if (inGamut(l, mid, h)) {
      low = mid
    } else {
      high = mid
    }
  }
  return low
}

function inGamut(l: number, c: number, h: number): boolean {
  const [r, g, b] = oklabToLinearSrgb(
    l,
    c * Math.cos(h * RAD),
    c * Math.sin(h * RAD),
  )
  return (
    r >= -GAMUT_EPSILON &&
    r <= 1 + GAMUT_EPSILON &&
    g >= -GAMUT_EPSILON &&
    g <= 1 + GAMUT_EPSILON &&
    b >= -GAMUT_EPSILON &&
    b <= 1 + GAMUT_EPSILON
  )
}

function linearSrgbToOklab(
  r: number,
  g: number,
  b: number,
): [number, number, number] {
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)

  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ]
}

function oklabToLinearSrgb(
  l: number,
  a: number,
  b: number,
): [number, number, number] {
  const l_ = l + 0.3963377774 * a + 0.2158037573 * b
  const m_ = l - 0.1055613458 * a - 0.0638541728 * b
  const s_ = l - 0.0894841775 * a - 1.291485548 * b

  const l3 = l_ * l_ * l_
  const m3 = m_ * m_ * m_
  const s3 = s_ * s_ * s_

  return [
    4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3,
    -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3,
    -0.0041960863 * l3 - 0.7034186147 * m3 + 1.707614701 * s3,
  ]
}

function srgbToLinear(channel: number): number {
  return channel <= 0.04045
    ? channel / 12.92
    : ((channel + 0.055) / 1.055) ** 2.4
}

function linearToSrgb(channel: number): number {
  return channel <= 0.0031308
    ? channel * 12.92
    : 1.055 * channel ** (1 / 2.4) - 0.055
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value))
}
