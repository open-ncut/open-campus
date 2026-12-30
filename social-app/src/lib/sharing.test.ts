import {Share} from 'react-native'
import {afterEach, beforeEach, describe, expect, it, jest} from '@jest/globals'

beforeEach(() => {
  jest.resetModules()
})

afterEach(() => {
  jest.restoreAllMocks()
})

function loadShareUrl({
  platform,
  nativeModule,
}: {
  platform: 'ios' | 'android' | 'web'
  nativeModule?: {
    isAvailable: boolean
    shareText: jest.Mock<(text: string) => Promise<unknown>>
  }
}) {
  const setStringAsync = jest.fn()
  const toastShow = jest.fn()
  jest.doMock('#/env', () => ({
    IS_IOS: platform === 'ios',
    IS_ANDROID: platform === 'android',
  }))
  jest.doMock('@bsky.app/expo-bluesky-swiss-army', () => ({
    Share: nativeModule ?? {isAvailable: false, shareText: jest.fn()},
  }))
  jest.doMock('expo-clipboard', () => ({setStringAsync}))
  jest.doMock('#/components/Toast', () => ({show: toastShow}))
  const {i18n}: typeof import('@lingui/core') = require('@lingui/core')
  i18n.loadAndActivate({locale: 'en', messages: {}})
  const sharing: typeof import('./sharing') = require('./sharing')
  return {shareUrl: sharing.shareUrl, setStringAsync, toastShow}
}

describe('shareUrl', () => {
  const url = 'https://campus.example/profile/alice.campus.local'
  const notice = 'Recipients must sign in to Open Campus to view this profile.'

  it('ignores webToastNotice on iOS and shares only the URL', async () => {
    const share = jest.spyOn(Share, 'share').mockResolvedValueOnce({
      action: Share.sharedAction,
      activityType: undefined,
    })
    const {shareUrl} = loadShareUrl({platform: 'ios'})

    await shareUrl(url, {webToastNotice: notice})
    expect(share).toHaveBeenCalledWith({url})
  })

  it('ignores webToastNotice on Android when using the native module', async () => {
    const shareText = jest
      .fn<(text: string) => Promise<unknown>>()
      .mockResolvedValue({action: 'sharedAction'})
    const {shareUrl} = loadShareUrl({
      platform: 'android',
      nativeModule: {isAvailable: true, shareText},
    })

    await shareUrl(url, {webToastNotice: notice})
    expect(shareText).toHaveBeenCalledWith(url)
  })

  it('ignores webToastNotice on Android fallback without the native module', async () => {
    const rnShare = jest.spyOn(Share, 'share').mockResolvedValueOnce({
      action: Share.sharedAction,
      activityType: undefined,
    })
    const {shareUrl} = loadShareUrl({platform: 'android'})

    await shareUrl(url, {webToastNotice: notice})
    expect(rnShare).toHaveBeenCalledWith({message: url})
  })

  it('copies the bare URL and shows a plain toast on web without a notice', async () => {
    const {shareUrl, setStringAsync, toastShow} = loadShareUrl({
      platform: 'web',
    })

    await expect(shareUrl(url)).resolves.toBeUndefined()
    expect(setStringAsync).toHaveBeenCalledWith(url)
    expect(toastShow).toHaveBeenCalledWith('Copied to clipboard', {
      type: 'success',
    })
  })

  it('copies the bare URL and appends webToastNotice to the web toast', async () => {
    const {shareUrl, setStringAsync, toastShow} = loadShareUrl({
      platform: 'web',
    })

    await expect(
      shareUrl(url, {webToastNotice: notice}),
    ).resolves.toBeUndefined()
    expect(setStringAsync).toHaveBeenCalledWith(url)
    expect(toastShow).toHaveBeenCalledWith(`Copied to clipboard\n${notice}`, {
      type: 'success',
    })
  })

  it('reports the chosen app on iOS', async () => {
    jest.spyOn(Share, 'share').mockResolvedValueOnce({
      action: Share.sharedAction,
      activityType: 'net.whatsapp.WhatsApp.ShareExtension',
    })
    const {shareUrl} = loadShareUrl({platform: 'ios'})

    await expect(shareUrl('https://bsky.app/x')).resolves.toEqual({
      status: 'shared',
      target: 'net.whatsapp.WhatsApp.ShareExtension',
    })
  })

  it('reports a dismissed share sheet on iOS', async () => {
    jest.spyOn(Share, 'share').mockResolvedValueOnce({
      action: Share.dismissedAction,
      activityType: undefined,
    })
    const {shareUrl} = loadShareUrl({platform: 'ios'})

    await expect(shareUrl('https://bsky.app/x')).resolves.toEqual({
      status: 'dismissed',
    })
  })

  it('uses the native module on Android when available', async () => {
    const shareText = jest
      .fn<(text: string) => Promise<unknown>>()
      .mockResolvedValue({action: 'sharedAction', target: 'com.whatsapp'})
    const rnShare = jest.spyOn(Share, 'share')
    const {shareUrl} = loadShareUrl({
      platform: 'android',
      nativeModule: {isAvailable: true, shareText},
    })

    await expect(shareUrl('https://bsky.app/x')).resolves.toEqual({
      status: 'shared',
      target: 'com.whatsapp',
    })
    expect(shareText).toHaveBeenCalledWith('https://bsky.app/x')
    expect(rnShare).not.toHaveBeenCalled()
  })

  it('falls back to React Native Share on Android without the native module', async () => {
    const rnShare = jest.spyOn(Share, 'share').mockResolvedValueOnce({
      action: Share.sharedAction,
      activityType: undefined,
    })
    const {shareUrl} = loadShareUrl({platform: 'android'})

    await expect(shareUrl('https://bsky.app/x')).resolves.toBeUndefined()
    expect(rnShare).toHaveBeenCalledWith({message: 'https://bsky.app/x'})
  })
})
