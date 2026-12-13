import {type Client, type Unknown$TypedObject} from '@atproto/lex'
import {updatePreferences} from '@bsky/sdk'
import {useMutation} from '@tanstack/react-query'

import {logger} from '#/logger'
import {usePdsClient} from '#/state/session'
import {getAccentThemes} from '#/alf/accent'
import {type AccentId} from '#/alf/accentPresets'
import {app, social} from '#/lexicons'
import {
  ACCENT_PREF_TYPE,
  parseAccentPref,
  type ParsedAccentPref,
} from './accent-pref-core'

export {ACCENT_PREF_TYPE, parseAccentPref}
export type {ParsedAccentPref}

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

/**
 * Writes the accent preference through the serialized preference updater so
 * concurrent preference changes cannot clobber each other.
 */
export function useSetAccentPrefMutation() {
  const client = usePdsClient()

  return useMutation({
    mutationFn: async (accent: AccentId) => {
      if (!client.did) return

      await client.call(updatePreferences, prefs => {
        const existing = prefs.find(isAccentPrefEntry)
        const color = getAccentThemes(accent).light.palette.primary_500
        const entry = {
          ...existing,
          ...social.opencampus.defs.accentPref.$build({accent, color}),
        } as Unknown$TypedObject

        return [...prefs.filter(p => !isAccentPrefEntry(p)), entry]
      })
    },
    onError: error => {
      logger.warn('Failed to sync accent preference', {
        safeMessage: error instanceof Error ? error.message : String(error),
      })
    },
  })
}

/**
 * Reads the accent preference without going through the structured
 * preferences query, which drops unknown preference types.
 */
export async function readAccentPref(
  client: Client,
): Promise<ParsedAccentPref> {
  const res = await client.call(app.bsky.actor.getPreferences)
  return parseAccentPref(res.preferences)
}
