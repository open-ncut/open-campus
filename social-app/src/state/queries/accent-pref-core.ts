import {type AccentId, isAccentId} from '#/alf/accentPresets'

/**
 * Keep in sync with `social.opencampus.defs#accentPref`; the query test
 * asserts both values match.
 */
export const ACCENT_PREF_TYPE = 'social.opencampus.defs#accentPref'

export type ParsedAccentPref = {
  /** Whether an accent entry exists at all, even if its value is unknown. */
  found: boolean
  accent?: AccentId
}

function isAccentPrefEntry(
  value: unknown,
): value is Record<string, unknown> & {$type: typeof ACCENT_PREF_TYPE} {
  return (
    typeof value === 'object' &&
    value !== null &&
    '$type' in value &&
    value.$type === ACCENT_PREF_TYPE
  )
}

export function parseAccentPref(
  preferences: readonly unknown[] | undefined,
): ParsedAccentPref {
  if (!Array.isArray(preferences)) {
    return {found: false}
  }

  const entry = preferences.find(isAccentPrefEntry)
  if (!entry) {
    return {found: false}
  }

  return isAccentId(entry.accent)
    ? {found: true, accent: entry.accent}
    : {found: true}
}
