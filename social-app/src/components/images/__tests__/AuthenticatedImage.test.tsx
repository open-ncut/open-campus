import {createElement as mockCreateElement} from 'react'
import {beforeEach, describe, expect, it, jest} from '@jest/globals'
import {act, render, screen} from '@testing-library/react-native'

const mockPrefetch = jest.fn<(...args: unknown[]) => Promise<boolean>>(() =>
  Promise.resolve(true),
)
const mockClearMemoryCache = jest.fn<() => Promise<boolean>>(() =>
  Promise.resolve(true),
)
const mockClearDiskCache = jest.fn<() => Promise<boolean>>(() =>
  Promise.resolve(true),
)

jest.mock('#/env', () => ({
  IS_NATIVE: true,
  IS_WEB: false,
  OPEN_CAMPUS_CLOSED: true,
}))

jest.mock('expo-image', () => {
  const MockImage = Object.assign(
    (props: Record<string, unknown>) => mockCreateElement('ExpoImage', props),
    {
      prefetch: (...args: unknown[]) => mockPrefetch(...args),
      clearMemoryCache: () => mockClearMemoryCache(),
      clearDiskCache: () => mockClearDiskCache(),
    },
  )
  const MockImageBackground = (props: Record<string, unknown>) =>
    mockCreateElement('ExpoImageBackground', props)
  return {
    Image: MockImage,
    ImageBackground: MockImageBackground,
  }
})

import {setBlobAccessToken} from '#/lib/media/blobAuth'
import {
  Image,
  ImageBackground,
  useBlobAccessToken,
} from '#/components/images/AuthenticatedImage'

const mockEnv = jest.requireMock<{IS_NATIVE: boolean}>('#/env')

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const LOCAL_ABS = `http://localhost:3000/blobs/${CID}`
const LOCAL_REL = `/blobs/${CID}`
const EXTERNAL = 'https://example.com/photo.jpg'

describe('AuthenticatedImage', () => {
  beforeEach(() => {
    mockEnv.IS_NATIVE = true
    setBlobAccessToken(undefined)
    mockPrefetch.mockReset().mockResolvedValue(true)
    mockClearMemoryCache.mockReset().mockResolvedValue(true)
    mockClearDiskCache.mockReset().mockResolvedValue(true)
  })

  it('injects Authorization header on native for local blob sources and re-renders on token changes', () => {
    setBlobAccessToken('jwt-initial')

    render(
      <Image
        source={{uri: LOCAL_ABS, headers: {'X-Custom': '1'}}}
        placeholder={{uri: LOCAL_REL}}
      />,
    )

    const img = screen.UNSAFE_getByType('ExpoImage' as never)
    expect(img.props.source).toEqual({
      uri: LOCAL_ABS,
      headers: {
        'X-Custom': '1',
        Authorization: 'Bearer jwt-initial',
      },
    })
    expect(img.props.placeholder).toEqual({
      uri: LOCAL_REL,
      headers: {
        Authorization: 'Bearer jwt-initial',
      },
    })

    act(() => {
      setBlobAccessToken('jwt-refreshed')
    })

    expect(screen.UNSAFE_getByType('ExpoImage' as never).props.source).toEqual({
      uri: LOCAL_ABS,
      headers: {
        'X-Custom': '1',
        Authorization: 'Bearer jwt-refreshed',
      },
    })

    act(() => {
      setBlobAccessToken(undefined)
    })

    expect(screen.UNSAFE_getByType('ExpoImage' as never).props.source).toEqual({
      uri: LOCAL_ABS,
      headers: {'X-Custom': '1'},
    })
  })

  it('leaves external sources untouched on native', () => {
    setBlobAccessToken('jwt-1')

    render(<Image source={{uri: EXTERNAL}} />)

    expect(screen.UNSAFE_getByType('ExpoImage' as never).props.source).toEqual({
      uri: EXTERNAL,
    })
  })

  it('leaves local blob sources untouched on web', () => {
    mockEnv.IS_NATIVE = false
    setBlobAccessToken('jwt-1')

    render(<Image source={LOCAL_REL} />)

    expect(screen.UNSAFE_getByType('ExpoImage' as never).props.source).toBe(
      LOCAL_REL,
    )
  })

  it('injects Authorization header for ImageBackground local blob sources on native', () => {
    setBlobAccessToken('jwt-poster')

    render(<ImageBackground source={{uri: LOCAL_ABS}} />)

    expect(
      screen.UNSAFE_getByType('ExpoImageBackground' as never).props.source,
    ).toEqual({
      uri: LOCAL_ABS,
      headers: {Authorization: 'Bearer jwt-poster'},
    })
  })

  it('adds Authorization header in static prefetch for local blobs and splits mixed arrays', async () => {
    setBlobAccessToken('jwt-prefetch')

    await Image.prefetch(LOCAL_REL, 'memory')
    expect(mockPrefetch).toHaveBeenCalledWith(LOCAL_REL, {
      cachePolicy: 'memory',
      headers: {Authorization: 'Bearer jwt-prefetch'},
    })

    mockPrefetch.mockClear()

    const ok = await Image.prefetch([LOCAL_ABS, EXTERNAL], {
      cachePolicy: 'disk',
      headers: {'X-Extra': 'yes'},
    })
    expect(ok).toBe(true)
    expect(mockPrefetch).toHaveBeenCalledTimes(2)
    expect(mockPrefetch).toHaveBeenCalledWith([LOCAL_ABS], {
      cachePolicy: 'disk',
      headers: {
        'X-Extra': 'yes',
        Authorization: 'Bearer jwt-prefetch',
      },
    })
    expect(mockPrefetch).toHaveBeenCalledWith([EXTERNAL], {
      cachePolicy: 'disk',
      headers: {'X-Extra': 'yes'},
    })
  })

  it('does not add Authorization header in static prefetch on web or for external-only URLs', async () => {
    setBlobAccessToken('jwt-prefetch')

    await Image.prefetch([EXTERNAL], 'memory')
    expect(mockPrefetch).toHaveBeenCalledWith([EXTERNAL], 'memory')

    mockPrefetch.mockClear()
    mockEnv.IS_NATIVE = false

    await Image.prefetch([LOCAL_ABS], 'memory')
    expect(mockPrefetch).toHaveBeenCalledWith([LOCAL_ABS], 'memory')
  })

  it('forwards cache clearing statics', async () => {
    await expect(Image.clearMemoryCache()).resolves.toBe(true)
    await expect(Image.clearDiskCache()).resolves.toBe(true)
    expect(mockClearMemoryCache).toHaveBeenCalledTimes(1)
    expect(mockClearDiskCache).toHaveBeenCalledTimes(1)
  })

  it('exposes reactive useBlobAccessToken hook', () => {
    function TokenProbe() {
      const token = useBlobAccessToken()
      return mockCreateElement('TokenValue', {token})
    }

    render(<TokenProbe />)
    expect(
      screen.UNSAFE_getByType('TokenValue' as never).props.token,
    ).toBeUndefined()

    act(() => {
      setBlobAccessToken('jwt-hook')
    })
    expect(screen.UNSAFE_getByType('TokenValue' as never).props.token).toBe(
      'jwt-hook',
    )

    act(() => {
      setBlobAccessToken(undefined)
    })
    expect(
      screen.UNSAFE_getByType('TokenValue' as never).props.token,
    ).toBeUndefined()
  })
})
