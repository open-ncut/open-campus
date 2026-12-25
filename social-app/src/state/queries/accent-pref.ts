import {type Client, type Unknown$TypedObject} from '@atproto/lex'
import {useMutation, useQueryClient} from '@tanstack/react-query'

import {logger} from '#/logger'
import {rawPreferencesQueryKey} from '#/state/queries/raw-preferences'
import {usePdsClient} from '#/state/session'
import {getAccentThemes} from '#/alf/accent'
import {type AccentId} from '#/alf/accentPresets'
import {main as appBskyActorGetPreferences} from '#/lexicons/app/bsky/actor/getPreferences'
import {accentPref as socialOpencampusDefsAccentPref} from '#/lexicons/social/opencampus/defs'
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
  const queryClient = useQueryClient()

  return useMutation({
    mutationFn: async (accent: AccentId) => {
      if (!client.did) return

      let nextEntry: Unknown$TypedObject | undefined

      const {updatePreferences} = await import('@bsky/sdk')
      await client.call(updatePreferences, prefs => {
        const existing = prefs.find(isAccentPrefEntry)
        const color = getAccentThemes(accent).light.palette.primary_500
        const entry = {
          ...existing,
          ...socialOpencampusDefsAccentPref.$build({accent, color}),
        } as Unknown$TypedObject
        nextEntry = entry

        return [...prefs.filter(p => !isAccentPrefEntry(p)), entry]
      })

      if (nextEntry) {
        queryClient.setQueryData<readonly unknown[] | undefined>(
          rawPreferencesQueryKey,
          preferences =>
            preferences
              ? [...preferences.filter(p => !isAccentPrefEntry(p)), nextEntry]
              : preferences,
        )
      }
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
  const res = await client.call(appBskyActorGetPreferences)
  return parseAccentPref(res.preferences)
}
