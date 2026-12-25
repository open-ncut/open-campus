import {type Unknown$TypedObject} from '@atproto/lex'
import {
  type QueryClient,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'

import {STALE} from '#/state/queries'
import {
  fetchRawPreferences,
  rawPreferencesQueryKey,
} from '#/state/queries/raw-preferences'
import {createQueryKey} from '#/state/queries/util'
import {usePdsClient} from '#/state/session'
import {contentFilterPref as socialOpencampusDefsContentFilterPref} from '#/lexicons/social/opencampus/defs'

export type ContentFilterPref = {
  hideUnfollowedSynced: boolean
}

export const CONTENT_FILTER_PREF_TYPE =
  socialOpencampusDefsContentFilterPref.$type

const DEFAULT_CONTENT_FILTER_PREF: ContentFilterPref = {
  hideUnfollowedSynced: false,
}

export const contentFilterPrefQueryKey = createQueryKey('content-filter', {})

const CONTENT_FILTERED_LIST_QUERY_ROOTS = [
  ['post-feed'],
  ['search-posts'],
  ['grouped-notifications'],
  ['feed-previews'],
] as const

/**
 * Synced-post filtering depends on each author's `viewer.following` state on
 * cached list items, so invalidate filtered list queries after follow/mute
 * changes when `hideUnfollowedSynced` is enabled.
 */
export function invalidateContentFilteredLists(queryClient: QueryClient) {
  const pref = queryClient.getQueryData<ContentFilterPref>(
    contentFilterPrefQueryKey,
  )
  if (pref?.hideUnfollowedSynced !== true) {
    return
  }

  for (const queryKey of CONTENT_FILTERED_LIST_QUERY_ROOTS) {
    void queryClient.invalidateQueries({queryKey})
  }
}

function isContentFilterPrefEntry(
  value: unknown,
): value is Record<string, unknown> & {$type: typeof CONTENT_FILTER_PREF_TYPE} {
  return (
    typeof value === 'object' &&
    value !== null &&
    '$type' in value &&
    value.$type === CONTENT_FILTER_PREF_TYPE
  )
}

export function parseContentFilterPref(
  preferences: readonly unknown[] | undefined,
): ContentFilterPref {
  if (!Array.isArray(preferences)) {
    return {...DEFAULT_CONTENT_FILTER_PREF}
  }

  const entry = preferences.find(isContentFilterPrefEntry)
  if (!entry) {
    return {...DEFAULT_CONTENT_FILTER_PREF}
  }

  return {
    hideUnfollowedSynced:
      typeof entry.hideUnfollowedSynced === 'boolean'
        ? entry.hideUnfollowedSynced
        : false,
  }
}

export function useContentFilterPrefQuery() {
  const client = usePdsClient()
  const queryClient = useQueryClient()

  return useQuery({
    staleTime: STALE.MINUTES.FIVE,
    queryKey: contentFilterPrefQueryKey,
    queryFn: async (): Promise<ContentFilterPref> => {
      if (!client.did) {
        return {...DEFAULT_CONTENT_FILTER_PREF}
      }
      const preferences = await fetchRawPreferences(queryClient, client)
      return parseContentFilterPref(preferences)
    },
  })
}

export function useSetContentFilterPrefMutation() {
  const client = usePdsClient()
  const queryClient = useQueryClient()

  return useMutation<ContentFilterPref, unknown, Partial<ContentFilterPref>>({
    mutationFn: async update => {
      let nextPref: ContentFilterPref = {...DEFAULT_CONTENT_FILTER_PREF}
      let nextEntry: Unknown$TypedObject | undefined

      const {updatePreferences} = await import('@bsky/sdk')
      await client.call(updatePreferences, prefs => {
        const existing = prefs.find(isContentFilterPrefEntry)
        const current = parseContentFilterPref(prefs)
        nextPref = {
          hideUnfollowedSynced:
            typeof update.hideUnfollowedSynced === 'boolean'
              ? update.hideUnfollowedSynced
              : current.hideUnfollowedSynced,
        }

        const entry = {
          ...existing,
          ...socialOpencampusDefsContentFilterPref.$build(nextPref),
        } as Unknown$TypedObject
        nextEntry = entry

        return [...prefs.filter(p => !isContentFilterPrefEntry(p)), entry]
      })

      /*
       * Write the new value straight into the cache. Invalidating the generic
       * preferences query here would re-fetch preferences and force every
       * mounted feed to re-moderate all cached pages again, which is a
       * noticeable main-thread stall after changing the switch. The content
       * filter pref is not part of the parsed preferences response anyway, so
       * only this dedicated query needs to change.
       */
      queryClient.setQueryData(contentFilterPrefQueryKey, nextPref)
      /*
       * Keep the shared raw preferences cache in sync too, so a later refetch
       * does not parse the pre-mutation entry.
       */
      queryClient.setQueryData<readonly unknown[] | undefined>(
        rawPreferencesQueryKey,
        preferences => {
          if (!preferences || !nextEntry) return preferences
          return [
            ...preferences.filter(p => !isContentFilterPrefEntry(p)),
            nextEntry,
          ]
        },
      )

      return nextPref
    },
  })
}
