jest.mock('react-native-mmkv', () => {
  const store = new Map<string, string>()
  return {
    __store: store,
    MMKV: class {
      getString(key: string) {
        return store.get(key)
      }
      set(key: string, value: string) {
        store.set(key, value)
      }
      delete(key: string) {
        store.delete(key)
      }
    },
  }
})

import {
  clearShareCardId,
  getShareCardId,
  setShareCardId,
  shouldTrackPostView,
  shouldTrackShareScan,
} from './attribution'
import {SHARE_CARD_STORAGE_KEY, SHARE_CARD_TTL_MS} from './attribution-utils'

const store = (
  jest.requireMock('react-native-mmkv') as {__store: Map<string, string>}
).__store

const POST_URI = 'at://did:plc:alice/app.bsky.feed.post/3kabc'

beforeEach(() => {
  store.clear()
  jest.restoreAllMocks()
})

describe('share-card attribution', () => {
  it('stores, clears, and expires a card id', () => {
    const now = Date.parse('2026-12-05T00:00:00Z')
    const nowSpy = jest.spyOn(Date, 'now').mockReturnValue(now)

    setShareCardId('sc_test123')
    expect(getShareCardId()).toBe('sc_test123')

    clearShareCardId()
    expect(getShareCardId()).toBeUndefined()

    setShareCardId('sc_test123')
    nowSpy.mockReturnValue(now + SHARE_CARD_TTL_MS + 1)
    expect(getShareCardId()).toBeUndefined()
    expect(store.has(SHARE_CARD_STORAGE_KEY)).toBe(false)
  })

  it('accepts new eight-character ids without the sc_ prefix', () => {
    setShareCardId('Ab12Cd34')
    expect(getShareCardId()).toBe('Ab12Cd34')
    expect(shouldTrackShareScan('Ab12Cd34')).toBe(true)
  })

  it('ignores malformed ids and values', () => {
    setShareCardId('not-a-card')
    expect(getShareCardId()).toBeUndefined()

    store.set(SHARE_CARD_STORAGE_KEY, 'not json')
    expect(getShareCardId()).toBeUndefined()
    expect(store.has(SHARE_CARD_STORAGE_KEY)).toBe(false)
  })

  it('dedupes daily scan and view markers', () => {
    const now = Date.parse('2026-12-05T00:00:00Z')
    const nowSpy = jest.spyOn(Date, 'now').mockReturnValue(now)

    expect(shouldTrackShareScan('sc_test123')).toBe(true)
    expect(shouldTrackShareScan('sc_test123')).toBe(false)
    expect(shouldTrackPostView(POST_URI)).toBe(true)
    expect(shouldTrackPostView(POST_URI)).toBe(false)

    nowSpy.mockReturnValue(now + 24 * 60 * 60 * 1000)
    expect(shouldTrackShareScan('sc_test123')).toBe(true)
    expect(shouldTrackPostView(POST_URI)).toBe(true)
  })
})
