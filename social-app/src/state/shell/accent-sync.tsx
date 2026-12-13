import {useCallback, useEffect, useRef} from 'react'

import {logger} from '#/logger'
import {
  readAccentPref,
  useSetAccentPrefMutation,
} from '#/state/queries/accent-pref'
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
  const {accent} = useThemePrefs()
  const {setAccent} = useSetThemePrefs()
  const {mutate: pushAccent} = useSetAccentPrefMutation()

  const accentRef = useRef(accent)
  useEffect(() => {
    accentRef.current = accent
  }, [accent])

  const did = client.did

  useEffect(() => {
    if (!did) return

    let cancelled = false
    const localAtStart = accentRef.current

    void (async () => {
      try {
        const pref = await readAccentPref(client)
        if (cancelled) return

        if (pref.accent) {
          if (
            accentRef.current === localAtStart &&
            pref.accent !== localAtStart
          ) {
            setAccent(pref.accent)
          }
          return
        }

        if (!pref.found) {
          // First sync for this account: keep the local choice.
          pushAccent(accentRef.current)
        }
      } catch (error) {
        logger.warn('Failed to load accent preference', {
          safeMessage: error instanceof Error ? error.message : String(error),
        })
      }
    })()

    return () => {
      cancelled = true
    }
  }, [client, did, setAccent, pushAccent])
}

/**
 * Applies an accent locally and pushes it to the account when signed in.
 */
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
