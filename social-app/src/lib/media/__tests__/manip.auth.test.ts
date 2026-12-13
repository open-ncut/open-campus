import {beforeEach, describe, expect, it, jest} from '@jest/globals'

const mockDownloadFileAsync =
  jest.fn<(...args: unknown[]) => Promise<unknown>>()
const mockAssetCreate = jest.fn<(...args: unknown[]) => Promise<void>>()
const mockSharingIsAvailable = jest.fn<() => Promise<boolean>>()
const mockSharingShareAsync = jest.fn<(...args: unknown[]) => Promise<void>>()
const mockRenderImage =
  jest.fn<(...args: unknown[]) => Promise<{uri: string}>>()
const mockGetSize =
  jest.fn<
    (
      uri: string,
      success: (width: number, height: number) => void,
      failure?: (error: unknown) => void,
    ) => void
  >()
const mockGetSizeWithHeaders =
  jest.fn<
    (
      uri: string,
      headers: Record<string, string>,
      success: (width: number, height: number) => void,
      failure?: (error: unknown) => void,
    ) => void
  >()

jest.mock('react-native', () => ({
  Image: {
    getSize: (
      uri: string,
      success: (width: number, height: number) => void,
      failure?: (error: unknown) => void,
    ) => mockGetSize(uri, success, failure),
    getSizeWithHeaders: (
      uri: string,
      headers: Record<string, string>,
      success: (width: number, height: number) => void,
      failure?: (error: unknown) => void,
    ) => mockGetSizeWithHeaders(uri, headers, success, failure),
  },
}))

jest.mock('expo-file-system', () => {
  class MockDirectory {
    uri: string
    exists = true
    constructor(base: string | {uri: string}, name?: string) {
      const prefix = typeof base === 'string' ? base : base.uri
      this.uri = name ? `${prefix}/${name}` : prefix
    }
    create() {}
    delete() {}
    list() {
      return []
    }
  }
  class MockFile {
    uri: string
    type = 'image/jpeg'
    exists = true
    size = 123
    constructor(base: string | {uri: string}, name?: string) {
      const prefix = typeof base === 'string' ? base : base.uri
      this.uri = name ? `${prefix}/${name}` : prefix
    }
    move(dest: {uri: string}) {
      this.uri = dest.uri
      return Promise.resolve()
    }
    copy(_dest: {uri: string}) {
      return Promise.resolve()
    }
    delete() {}
    static downloadFileAsync = (...args: unknown[]) =>
      mockDownloadFileAsync(...args)
  }
  return {
    Directory: MockDirectory,
    EncodingType: {Base64: 'base64'},
    File: MockFile,
    Paths: {
      cache: 'file:///cache',
      info: () => ({exists: false, isDirectory: false}),
    },
  }
})

jest.mock('expo-image-manipulator', () => ({
  SaveFormat: {JPEG: 'jpeg'},
}))

jest.mock('expo-sharing', () => ({
  isAvailableAsync: () => mockSharingIsAvailable(),
  shareAsync: (...args: unknown[]) => mockSharingShareAsync(...args),
}))

jest.mock('#/env', () => ({
  IS_ANDROID: false,
  IS_IOS: true,
  IS_NATIVE: true,
  IS_WEB: false,
}))

jest.mock('#/logger', () => ({
  logger: {
    info: jest.fn(),
    error: jest.fn(),
  },
}))

jest.mock('#/lib/media/image-manipulator', () => ({
  renderImage: (...args: unknown[]) => mockRenderImage(...args),
}))

jest.mock('#/lib/media/media-library', () => ({
  Album: {
    get: jest.fn(),
    create: jest.fn(),
  },
  Asset: {
    create: (...args: unknown[]) => mockAssetCreate(...args),
  },
}))

import {setBlobAccessToken} from '#/lib/media/blobAuth'
import {
  getImageDim,
  saveImageToMediaLibrary,
  shareImageModal,
} from '#/lib/media/manip'

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const LOCAL_BLOB = `http://localhost:3000/blobs/${CID}`
const EXTERNAL_IMAGE = 'https://example.com/photo.jpg'

describe('manip native blob authentication', () => {
  beforeEach(() => {
    setBlobAccessToken(undefined)
    mockDownloadFileAsync.mockReset().mockResolvedValue({
      uri: 'file:///cache/tmp.jpg',
      type: 'image/jpeg',
      move: jest.fn<() => Promise<void>>().mockResolvedValue(undefined),
    })
    mockAssetCreate.mockReset().mockResolvedValue(undefined)
    mockSharingIsAvailable.mockReset().mockResolvedValue(true)
    mockSharingShareAsync.mockReset().mockResolvedValue(undefined)
    mockRenderImage
      .mockReset()
      .mockResolvedValue({uri: 'file:///cache/rendered.jpg'})
    mockGetSize.mockReset()
    mockGetSizeWithHeaders.mockReset()
  })

  it('passes Authorization header in saveImageToMediaLibrary for local blob URIs', async () => {
    setBlobAccessToken('jwt-save')

    await saveImageToMediaLibrary({uri: LOCAL_BLOB})

    expect(mockDownloadFileAsync).toHaveBeenCalledTimes(1)
    const [uri, , options] = mockDownloadFileAsync.mock.calls[0] as [
      string,
      unknown,
      Record<string, unknown>,
    ]
    expect(uri).toBe(LOCAL_BLOB)
    expect(options.headers).toEqual({Authorization: 'Bearer jwt-save'})
  })

  it('does not pass Authorization header in saveImageToMediaLibrary for external URIs or missing token', async () => {
    setBlobAccessToken('jwt-save')
    await saveImageToMediaLibrary({uri: EXTERNAL_IMAGE})
    const [, , extOpts] = mockDownloadFileAsync.mock.calls[0] as [
      string,
      unknown,
      Record<string, unknown>,
    ]
    expect(extOpts.headers).toBeUndefined()

    mockDownloadFileAsync.mockClear()
    setBlobAccessToken(undefined)
    await saveImageToMediaLibrary({uri: LOCAL_BLOB})
    const [, , noTokenOpts] = mockDownloadFileAsync.mock.calls[0] as [
      string,
      unknown,
      Record<string, unknown>,
    ]
    expect(noTokenOpts.headers).toBeUndefined()
  })

  it('passes Authorization header in shareImageModal only for local blob URIs', async () => {
    setBlobAccessToken('jwt-share')
    await shareImageModal({uri: LOCAL_BLOB})
    const [, , localOpts] = mockDownloadFileAsync.mock.calls[0] as [
      string,
      unknown,
      Record<string, unknown>,
    ]
    expect(localOpts.headers).toEqual({Authorization: 'Bearer jwt-share'})

    mockDownloadFileAsync.mockClear()
    await shareImageModal({uri: EXTERNAL_IMAGE})
    const [, , extOpts] = mockDownloadFileAsync.mock.calls[0] as [
      string,
      unknown,
      Record<string, unknown>,
    ]
    expect(extOpts.headers).toBeUndefined()
  })

  it('uses getSizeWithHeaders for local blob URIs when token exists and getSize otherwise', async () => {
    mockGetSizeWithHeaders.mockImplementation((_uri, _headers, success) => {
      success(800, 600)
    })
    mockGetSize.mockImplementation((_uri, success) => {
      success(400, 300)
    })

    setBlobAccessToken('jwt-dim')
    await expect(getImageDim(LOCAL_BLOB)).resolves.toEqual({
      width: 800,
      height: 600,
    })
    expect(mockGetSizeWithHeaders).toHaveBeenCalledWith(
      LOCAL_BLOB,
      {Authorization: 'Bearer jwt-dim'},
      expect.any(Function),
      expect.any(Function),
    )
    expect(mockGetSize).not.toHaveBeenCalled()

    mockGetSizeWithHeaders.mockClear()
    await expect(getImageDim(EXTERNAL_IMAGE)).resolves.toEqual({
      width: 400,
      height: 300,
    })
    expect(mockGetSizeWithHeaders).not.toHaveBeenCalled()
    expect(mockGetSize).toHaveBeenCalledWith(
      EXTERNAL_IMAGE,
      expect.any(Function),
      expect.any(Function),
    )

    mockGetSize.mockClear()
    setBlobAccessToken(undefined)
    await expect(getImageDim(LOCAL_BLOB)).resolves.toEqual({
      width: 400,
      height: 300,
    })
    expect(mockGetSizeWithHeaders).not.toHaveBeenCalled()
    expect(mockGetSize).toHaveBeenCalledTimes(1)
  })
})
