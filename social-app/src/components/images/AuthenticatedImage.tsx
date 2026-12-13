import {useSyncExternalStore} from 'react'
import {
  Image as ExpoImage,
  ImageBackground as ExpoImageBackground,
  type ImageBackgroundProps,
  type ImageCacheConfig,
  type ImageLoadOptions,
  type ImagePrefetchOptions,
  type ImageProps,
  type ImageRef,
  type ImageSource,
} from 'expo-image'

import {
  getBlobAccessToken,
  isLocalBlobUri,
  subscribeBlobAccessToken,
  withBlobAuth,
} from '#/lib/media/blobAuth'
import {IS_NATIVE} from '#/env'

export type * from 'expo-image'

function callExpoPrefetch(
  urls: string | string[],
  options?: ImagePrefetchOptions | ImagePrefetchOptions['cachePolicy'],
): Promise<boolean> {
  if (typeof ExpoImage?.prefetch !== 'function') {
    return Promise.resolve(false)
  }
  if (options === undefined) {
    return ExpoImage.prefetch(urls)
  }
  return ExpoImage.prefetch(urls, options as ImagePrefetchOptions)
}

function buildAuthPrefetchOptions(
  options:
    ImagePrefetchOptions | ImagePrefetchOptions['cachePolicy'] | undefined,
  token: string,
): ImagePrefetchOptions {
  if (typeof options === 'string') {
    return {
      cachePolicy: options,
      headers: {
        Authorization: `Bearer ${token}`,
      },
    }
  }
  if (options && typeof options === 'object') {
    return {
      ...options,
      headers: {
        ...options.headers,
        Authorization: `Bearer ${token}`,
      },
    }
  }
  return {
    headers: {
      Authorization: `Bearer ${token}`,
    },
  }
}

function prefetch(
  urls: string | string[],
  cachePolicy?: ImagePrefetchOptions['cachePolicy'],
): Promise<boolean>
function prefetch(
  urls: string | string[],
  options?: ImagePrefetchOptions,
): Promise<boolean>
async function prefetch(
  urls: string | string[],
  options?: ImagePrefetchOptions | ImagePrefetchOptions['cachePolicy'],
): Promise<boolean> {
  if (typeof ExpoImage?.prefetch !== 'function') {
    return false
  }
  const token = IS_NATIVE ? getBlobAccessToken() : undefined
  if (!token) {
    return callExpoPrefetch(urls, options)
  }

  const list = Array.isArray(urls) ? urls : [urls]
  const localUrls: string[] = []
  const externalUrls: string[] = []
  for (const url of list) {
    if (isLocalBlobUri(url)) {
      localUrls.push(url)
    } else {
      externalUrls.push(url)
    }
  }

  if (localUrls.length === 0) {
    return callExpoPrefetch(urls, options)
  }

  const authOptions = buildAuthPrefetchOptions(options, token)
  if (externalUrls.length === 0) {
    return callExpoPrefetch(
      Array.isArray(urls) ? localUrls : localUrls[0],
      authOptions,
    )
  }

  const [localOk, externalOk] = await Promise.all([
    callExpoPrefetch(localUrls, authOptions),
    callExpoPrefetch(externalUrls, options),
  ])
  return Boolean(localOk && externalOk)
}

function clearMemoryCache(): Promise<boolean> {
  if (typeof ExpoImage?.clearMemoryCache !== 'function') {
    return Promise.resolve(false)
  }
  return ExpoImage.clearMemoryCache()
}

function clearDiskCache(): Promise<boolean> {
  if (typeof ExpoImage?.clearDiskCache !== 'function') {
    return Promise.resolve(false)
  }
  return ExpoImage.clearDiskCache()
}

function getCachePathAsync(cacheKey: string): Promise<string | null> {
  if (typeof ExpoImage?.getCachePathAsync !== 'function') {
    return Promise.resolve(null)
  }
  return ExpoImage.getCachePathAsync(cacheKey)
}

function writeToCacheAsync(
  source: string | ImageRef,
  cacheKey: string,
): Promise<void> {
  if (typeof ExpoImage?.writeToCacheAsync !== 'function') {
    return Promise.resolve()
  }
  return ExpoImage.writeToCacheAsync(source, cacheKey)
}

function readFromCacheAsync(cacheKey: string): Promise<ImageRef | null> {
  if (typeof ExpoImage?.readFromCacheAsync !== 'function') {
    return Promise.resolve(null)
  }
  return ExpoImage.readFromCacheAsync(cacheKey)
}

function configureCache(config: ImageCacheConfig): void {
  if (typeof ExpoImage?.configureCache === 'function') {
    ExpoImage.configureCache(config)
  }
}

function generateBlurhashAsync(
  source: string | ImageRef,
  numberOfComponents: [number, number] | {width: number; height: number},
): Promise<string | null> {
  if (typeof ExpoImage?.generateBlurhashAsync !== 'function') {
    return Promise.resolve(null)
  }
  return ExpoImage.generateBlurhashAsync(source, numberOfComponents)
}

function generateThumbhashAsync(source: string | ImageRef): Promise<string> {
  if (typeof ExpoImage?.generateThumbhashAsync !== 'function') {
    return Promise.resolve('')
  }
  return ExpoImage.generateThumbhashAsync(source)
}

function loadAsync(
  source: ImageSource | string | number,
  options?: ImageLoadOptions,
): Promise<ImageRef> {
  if (typeof ExpoImage?.loadAsync !== 'function') {
    return Promise.reject(
      new Error('expo-image Image.loadAsync is unavailable'),
    )
  }
  const authSource = withBlobAuth(source, getBlobAccessToken())
  return ExpoImage.loadAsync(authSource, options)
}

export function useBlobAccessToken(): string | undefined {
  return useSyncExternalStore(
    subscribeBlobAccessToken,
    getBlobAccessToken,
    getBlobAccessToken,
  )
}

function AuthenticatedImage({source, placeholder, ...rest}: ImageProps) {
  const token = useBlobAccessToken()
  const authSource = withBlobAuth(source, token) as ImageProps['source']
  if (placeholder !== undefined) {
    return (
      <ExpoImage
        {...rest}
        source={authSource}
        placeholder={
          withBlobAuth(placeholder, token) as ImageProps['placeholder']
        }
      />
    )
  }
  return <ExpoImage {...rest} source={authSource} />
}

export const Image = Object.assign(AuthenticatedImage, {
  prefetch,
  clearMemoryCache,
  clearDiskCache,
  getCachePathAsync,
  writeToCacheAsync,
  readFromCacheAsync,
  configureCache,
  generateBlurhashAsync,
  generateThumbhashAsync,
  loadAsync,
})

export function ImageBackground({
  source,
  placeholder,
  ...rest
}: ImageBackgroundProps) {
  const token = useBlobAccessToken()
  if (!ExpoImageBackground) {
    return null
  }
  const authSource = withBlobAuth(
    source,
    token,
  ) as ImageBackgroundProps['source']
  if (placeholder !== undefined) {
    return (
      <ExpoImageBackground
        {...rest}
        source={authSource}
        placeholder={
          withBlobAuth(
            placeholder,
            token,
          ) as ImageBackgroundProps['placeholder']
        }
      />
    )
  }
  return <ExpoImageBackground {...rest} source={authSource} />
}
