/**
 * Accent color presets.
 *
 * The anchor is only used to pick an OKLCH hue; lightness and chroma for every
 * palette step are inherited from the matching default theme, so contrast
 * behavior stays close to the shipped blue.
 *
 * Red and green are intentionally absent: they collide with negative/positive
 * semantics (errors, success).
 */
export const ACCENT_IDS = [
  'blue',
  'teal',
  'purple',
  'pink',
  'orange',
  'indigo',
] as const

export type AccentId = (typeof ACCENT_IDS)[number]

export const DEFAULT_ACCENT: AccentId = 'blue'

export type AccentPreset = {
  id: AccentId
  anchor: string
}

export const ACCENT_PRESETS: readonly AccentPreset[] = [
  {id: 'blue', anchor: '#006AFF'},
  {id: 'teal', anchor: '#0D9488'},
  {id: 'purple', anchor: '#7C3AED'},
  {id: 'pink', anchor: '#EC4899'},
  {id: 'orange', anchor: '#F97316'},
  {id: 'indigo', anchor: '#4F46E5'},
]

export function isAccentId(value: unknown): value is AccentId {
  return (
    typeof value === 'string' &&
    (ACCENT_IDS as readonly string[]).includes(value)
  )
}

/**
 * Resolves a stored preference value, falling back to the default preset.
 */
export function resolveAccent(value: unknown): AccentId {
  return isAccentId(value) ? value : DEFAULT_ACCENT
}
