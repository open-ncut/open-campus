import {useCallback, useEffect, useRef} from 'react'

import {logger} from '#/logger'
import {
  parseAccentPref,
  useSetAccentPrefMutation,
} from '#/state/queries/accent-pref'
import {useRawPreferencesQuery} from '#/state/queries/raw-preferences'
import {usePdsClient} from '#/state/session'
import {type AccentId} from '#/alf/accentPresets'
import {useSetThemePrefs, useThemePrefs} from './color-mode'

/**
 * Loads the account-level accent once per session and seeds it from the local
 * value when the account has none yet. Server values win, but a change made
 * while the initial read is in flight is not clobbered.
 */
export function useAccentSync() {
  const client = usePdsClient()
  const rawPreferences = useRawPreferencesQuery()
  const {accent} = useThemePrefs()
  const {setAccent} = useSetThemePrefs()
  const {mutate: pushAccent} = useSetAccentPrefMutation()

  const accentRef = useRef(accent)
  useEffect(() => {
    accentRef.current = accent
  }, [accent])

  const did = client.did
  const startedDidRef = useRef<string | undefined>(undefined)
  const localAtStartRef = useRef<AccentId>(accent)
  const settledDidRef = useRef<string | undefined>(undefined)

  useEffect(() => {
    if (startedDidRef.current === did) return
    startedDidRef.current = did
    localAtStartRef.current = accentRef.current
    settledDidRef.current = undefined
  }, [did])

  useEffect(() => {
    if (!did || settledDidRef.current === did) return
    if (rawPreferences.status === 'pending') return

    settledDidRef.current = did

    if (rawPreferences.status === 'error') {
      const error = rawPreferences.error
      logger.warn('Failed to load accent preference', {
        safeMessage: error instanceof Error ? error.message : String(error),
      })
      return
    }

    const localAtStart = localAtStartRef.current
    const pref = parseAccentPref(rawPreferences.data)
    if (pref.accent) {
      if (accentRef.current === localAtStart && pref.accent !== localAtStart) {
        setAccent(pref.accent)
      }
      return
    }

    if (!pref.found) {
      // First sync for this account: keep the local choice.
      pushAccent(accentRef.current)
    }
  }, [
    did,
    rawPreferences.data,
    rawPreferences.error,
    rawPreferences.status,
    setAccent,
    pushAccent,
  ])
}

export function useSetAccentSynced() {
  const client = usePdsClient()
  const {setAccent} = useSetThemePrefs()
  const {mutate: pushAccent} = useSetAccentPrefMutation()

  return useCallback(
    (accent: AccentId) => {
      setAccent(accent)
      if (client.did) {
        pushAccent(accent)
      }
    },
    [client.did, setAccent, pushAccent],
  )
}

/**
 * Mount below `QueryProvider`: the sync hook uses a react-query mutation.
 */
export function AccentSync() {
  useAccentSync()
  return null
}
