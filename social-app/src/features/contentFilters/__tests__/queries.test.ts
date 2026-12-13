import {QueryClient} from '@tanstack/react-query'

import {
  CONTENT_FILTER_PREF_TYPE,
  contentFilterPrefQueryKey,
  invalidateContentFilteredLists,
  parseContentFilterPref,
} from '../queries'

jest.mock('#/state/queries/preferences', () => ({
  preferencesQueryKey: ['getPreferences', {}, {persistedVersion: 1}],
}))

jest.mock('#/state/session', () => ({
  usePdsClient: jest.fn(),
}))

describe('parseContentFilterPref', () => {
  it('returns false when preference is missing', () => {
    expect(parseContentFilterPref([])).toEqual({
      hideUnfollowedSynced: false,
    })
    expect(parseContentFilterPref(undefined)).toEqual({
      hideUnfollowedSynced: false,
    })
  })

  it('returns true when hideUnfollowedSynced is explicitly true', () => {
    expect(
      parseContentFilterPref([
        {
          $type: CONTENT_FILTER_PREF_TYPE,
          hideUnfollowedSynced: true,
        },
      ]),
    ).toEqual({
      hideUnfollowedSynced: true,
    })
  })

  it('returns false when hideUnfollowedSynced is malformed or omitted', () => {
    expect(
      parseContentFilterPref([
        {
          $type: CONTENT_FILTER_PREF_TYPE,
          hideUnfollowedSynced: 'true',
        },
      ]),
    ).toEqual({
      hideUnfollowedSynced: false,
    })

    expect(
      parseContentFilterPref([
        {
          $type: CONTENT_FILTER_PREF_TYPE,
          hideUnfollowedSynced: 1,
        },
      ]),
    ).toEqual({
      hideUnfollowedSynced: false,
    })

    expect(
      parseContentFilterPref([
        {
          $type: CONTENT_FILTER_PREF_TYPE,
          hideUnfollowedSynced: null,
        },
      ]),
    ).toEqual({
      hideUnfollowedSynced: false,
    })

    expect(
      parseContentFilterPref([
        {
          $type: CONTENT_FILTER_PREF_TYPE,
        },
      ]),
    ).toEqual({
      hideUnfollowedSynced: false,
    })
  })

  it('ignores other preferences', () => {
    expect(
      parseContentFilterPref([
        {
          $type: 'app.bsky.actor.defs#adultContentPref',
          enabled: true,
        },
        {
          $type: 'app.bsky.actor.defs#verificationPrefs',
          hideBadges: true,
        },
        null,
        'unexpected',
      ]),
    ).toEqual({
      hideUnfollowedSynced: false,
    })

    expect(
      parseContentFilterPref([
        {
          $type: 'app.bsky.actor.defs#adultContentPref',
          enabled: true,
        },
        {
          $type: CONTENT_FILTER_PREF_TYPE,
          hideUnfollowedSynced: true,
        },
        {
          $type: 'app.bsky.actor.defs#mutedWordsPref',
          items: [],
        },
      ]),
    ).toEqual({
      hideUnfollowedSynced: true,
    })
  })
})

describe('invalidateContentFilteredLists', () => {
  it('returns early when pref is missing or disabled', () => {
    const queryClient = new QueryClient()
    const invalidateSpy = jest
      .spyOn(queryClient, 'invalidateQueries')
      .mockResolvedValue(undefined)

    invalidateContentFilteredLists(queryClient)
    expect(invalidateSpy).not.toHaveBeenCalled()

    queryClient.setQueryData(contentFilterPrefQueryKey, {
      hideUnfollowedSynced: false,
    })
    invalidateContentFilteredLists(queryClient)
    expect(invalidateSpy).not.toHaveBeenCalled()
  })

  it('invalidates filtered list query roots when hideUnfollowedSynced is true', () => {
    const queryClient = new QueryClient()
    const invalidateSpy = jest
      .spyOn(queryClient, 'invalidateQueries')
      .mockResolvedValue(undefined)

    queryClient.setQueryData(contentFilterPrefQueryKey, {
      hideUnfollowedSynced: true,
    })
    invalidateContentFilteredLists(queryClient)

    expect(invalidateSpy).toHaveBeenCalledTimes(4)
    expect(invalidateSpy).toHaveBeenNthCalledWith(1, {queryKey: ['post-feed']})
    expect(invalidateSpy).toHaveBeenNthCalledWith(2, {
      queryKey: ['search-posts'],
    })
    expect(invalidateSpy).toHaveBeenNthCalledWith(3, {
      queryKey: ['grouped-notifications'],
    })
    expect(invalidateSpy).toHaveBeenNthCalledWith(4, {
      queryKey: ['feed-previews'],
    })
  })
})
