import {beforeEach, describe, expect, it, jest} from '@jest/globals'

jest.mock('#/env', () => ({
  IS_NATIVE: true,
  IS_WEB: false,
  OPEN_CAMPUS_CLOSED: true,
}))

import {
  getBlobAccessToken,
  isLocalBlobUri,
  setBlobAccessToken,
  subscribeBlobAccessToken,
  withBlobAuth,
} from '#/lib/media/blobAuth'

const mockEnv = jest.requireMock<{IS_NATIVE: boolean}>('#/env')

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const LOCAL_ABS = `http://localhost:3000/blobs/${CID}`
const LOCAL_REL = `/blobs/${CID}`

describe('blobAuth', () => {
  beforeEach(() => {
    mockEnv.IS_NATIVE = true
    setBlobAccessToken(undefined)
  })

  describe('token store', () => {
    it('stores token and notifies listeners only when the value changes', () => {
      const listener = jest.fn()
      const unsubscribe = subscribeBlobAccessToken(listener)

      expect(getBlobAccessToken()).toBeUndefined()

      setBlobAccessToken(undefined)
      setBlobAccessToken('')
      expect(listener).not.toHaveBeenCalled()

      setBlobAccessToken('jwt-1')
      expect(getBlobAccessToken()).toBe('jwt-1')
      expect(listener).toHaveBeenCalledTimes(1)

      setBlobAccessToken('jwt-1')
      expect(listener).toHaveBeenCalledTimes(1)

      setBlobAccessToken('jwt-2')
      expect(getBlobAccessToken()).toBe('jwt-2')
      expect(listener).toHaveBeenCalledTimes(2)

      setBlobAccessToken(undefined)
      expect(getBlobAccessToken()).toBeUndefined()
      expect(listener).toHaveBeenCalledTimes(3)

      unsubscribe()
      setBlobAccessToken('jwt-3')
      expect(listener).toHaveBeenCalledTimes(3)
    })
  })

  describe('isLocalBlobUri', () => {
    it.each([
      LOCAL_REL,
      '/blobs/abc',
      LOCAL_ABS,
      'http://localhost:3000/blobs/abc?size=small',
    ])('accepts local blob URI %s', uri => {
      expect(isLocalBlobUri(uri)).toBe(true)
    })

    it.each([
      'http://localhost:3000/xrpc/app.bsky.feed.getTimeline',
      'http://localhost:3000/assets/logo.png',
      'http://localhost:3000/blobs',
      '/blobs/../xrpc/app.bsky.feed.getTimeline',
      '/assets/icon.png',
      `https://example.com/blobs/${CID}`,
      `http://localhost:3001/blobs/${CID}`,
      `//evil.example/blobs/${CID}`,
      `file:///blobs/${CID}`,
      'file:///data/user/0/cache/photo.jpg',
      'data:image/png;base64,AAAA',
      `blob:http://localhost:3000/blobs/${CID}`,
      'sf:star.fill',
      'http://[invalid',
      '',
      '   ',
    ])('rejects non-local or non-blob URI %s', uri => {
      expect(isLocalBlobUri(uri)).toBe(false)
    })
  })

  describe('withBlobAuth', () => {
    it('adds Authorization header to local string sources on native', () => {
      expect(withBlobAuth(LOCAL_REL, 'jwt-1')).toEqual({
        uri: LOCAL_REL,
        headers: {Authorization: 'Bearer jwt-1'},
      })
      expect(withBlobAuth(LOCAL_ABS, 'jwt-1')).toEqual({
        uri: LOCAL_ABS,
        headers: {Authorization: 'Bearer jwt-1'},
      })
    })

    it('merges Authorization with existing headers on source objects', () => {
      const source = {
        uri: LOCAL_ABS,
        cacheKey: 'thumb-1',
        headers: {
          Accept: 'image/webp',
          'X-Test': 'yes',
        },
      }
      expect(withBlobAuth(source, 'jwt-1')).toEqual({
        uri: LOCAL_ABS,
        cacheKey: 'thumb-1',
        headers: {
          Accept: 'image/webp',
          'X-Test': 'yes',
          Authorization: 'Bearer jwt-1',
        },
      })
    })

    it('authenticates local entries in arrays and leaves external entries untouched', () => {
      const externalObj = {
        uri: 'https://example.com/photo.jpg',
        headers: {'X-Keep': '1'},
      }
      const localObj = {
        uri: LOCAL_ABS,
        headers: {'X-Keep': '2'},
      }
      const result = withBlobAuth(
        [LOCAL_REL, 'https://example.com/other.jpg', localObj, externalObj],
        'jwt-1',
      )

      expect(result).toEqual([
        {uri: LOCAL_REL, headers: {Authorization: 'Bearer jwt-1'}},
        'https://example.com/other.jpg',
        {
          uri: LOCAL_ABS,
          headers: {'X-Keep': '2', Authorization: 'Bearer jwt-1'},
        },
        externalObj,
      ])
      expect(result[3]).toBe(externalObj)
    })

    it('leaves external URIs, file/data URIs, numeric assets, and missing tokens untouched', () => {
      const externalObj = {uri: 'https://example.com/photo.jpg'}
      const fileObj = {uri: 'file:///tmp/photo.jpg'}
      const dataObj = {uri: 'data:image/jpeg;base64,AAAA'}
      const blurhashObj = {blurhash: 'LEHV6nWB2yk8pyo0adR*.7kCMdnj'}
      const localObj = {uri: LOCAL_ABS}

      expect(withBlobAuth('https://example.com/photo.jpg', 'jwt-1')).toBe(
        'https://example.com/photo.jpg',
      )
      expect(withBlobAuth(externalObj, 'jwt-1')).toBe(externalObj)
      expect(withBlobAuth(fileObj, 'jwt-1')).toBe(fileObj)
      expect(withBlobAuth(dataObj, 'jwt-1')).toBe(dataObj)
      expect(withBlobAuth(blurhashObj, 'jwt-1')).toBe(blurhashObj)
      expect(withBlobAuth(42, 'jwt-1')).toBe(42)
      expect(withBlobAuth(null, 'jwt-1')).toBeNull()
      expect(withBlobAuth(undefined, 'jwt-1')).toBeUndefined()
      expect(withBlobAuth(localObj, undefined)).toBe(localObj)
      expect(withBlobAuth(LOCAL_REL, undefined)).toBe(LOCAL_REL)
    })

    it('leaves all sources untouched on web', () => {
      mockEnv.IS_NATIVE = false
      const localObj = {uri: LOCAL_ABS, headers: {'X-Keep': '1'}}
      const list = [LOCAL_REL, localObj]

      expect(withBlobAuth(LOCAL_REL, 'jwt-1')).toBe(LOCAL_REL)
      expect(withBlobAuth(localObj, 'jwt-1')).toBe(localObj)
      expect(withBlobAuth(list, 'jwt-1')).toBe(list)
    })
  })
})
