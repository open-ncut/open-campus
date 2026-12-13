import {renderHook} from '@testing-library/react-native'

import {FeedTuner} from '#/lib/api/feed-manip'
import {useFeedTuners} from './feed-tuners'

let mockOpenCampusClosed = false

jest.mock('#/env', () => ({
  get OPEN_CAMPUS_CLOSED() {
    return mockOpenCampusClosed
  },
}))

jest.mock('#/lib/api/feed/home', () => ({
  FALLBACK_MARKER_POST: {post: {uri: 'at://did:plc:test/app.bsky.feed.post/1'}},
}))

jest.mock('#/state/queries/preferences', () => ({
  usePreferencesQuery: () => ({data: undefined}),
}))

jest.mock('#/state/session', () => ({
  useSession: () => ({currentAccount: undefined}),
}))

jest.mock('./languages', () => ({
  useLanguagePrefs: () => ({contentLanguages: ['zh']}),
}))

describe('Replies feed tuners', () => {
  beforeEach(() => {
    mockOpenCampusClosed = false
  })

  it.each(['posts_with_replies', 'posts_and_replies_only'] as const)(
    'keeps defensive repost removal for %s on older AppViews',
    filter => {
      const {result} = renderHook(() =>
        useFeedTuners(`author|did:plc:alice|${filter}`),
      )
      expect(result.current).toEqual([FeedTuner.removeReposts])
    },
  )
})

describe('Custom feed tuners', () => {
  const feedDesc =
    'feedgen|at://did:web:campus.local/app.bsky.feed.generator/all' as const

  beforeEach(() => {
    mockOpenCampusClosed = false
  })

  it('skips language filtering in closed campus mode', () => {
    mockOpenCampusClosed = true
    const {result} = renderHook(() => useFeedTuners(feedDesc))
    expect(result.current).toEqual([FeedTuner.removeMutedThreads])
  })

  it('keeps language filtering outside closed campus mode', () => {
    mockOpenCampusClosed = false
    const {result} = renderHook(() => useFeedTuners(feedDesc))
    expect(result.current).toHaveLength(2)
    expect(result.current[1]).toBe(FeedTuner.removeMutedThreads)
  })
})
