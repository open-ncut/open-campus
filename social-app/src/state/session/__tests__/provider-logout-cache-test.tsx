import {beforeEach, describe, expect, it, jest} from '@jest/globals'
import {act, render} from '@testing-library/react-native'

const mockClearMemoryCache = jest.fn<() => Promise<boolean>>(() =>
  Promise.resolve(true),
)
const mockClearDiskCache = jest.fn<() => Promise<boolean>>(() =>
  Promise.resolve(true),
)

jest.mock('expo-image', () => ({
  Image: {
    clearMemoryCache: () => mockClearMemoryCache(),
    clearDiskCache: () => mockClearDiskCache(),
  },
}))
jest.mock('#/state/persisted', () => {
  const {
    defaults,
  }: typeof import('#/state/persisted/schema') = require('#/state/persisted/schema')
  return {
    defaults,
    get: (key: keyof typeof defaults) => defaults[key],
    write: () => Promise.resolve(),
    readLatest: (key: keyof typeof defaults) => defaults[key],
    onUpdate: () => () => {},
  }
})
jest.mock('#/state/util', () => ({useCloseAllActiveElements: () => () => {}}))
jest.mock('#/components/dialogs/Context', () => ({
  useGlobalDialogsControlContext: () => ({signinDialogControl: {open() {}}}),
}))
jest.mock('#/analytics', () => ({
  AnalyticsContext: ({children}: {children: React.ReactNode}) => children,
  useAnalyticsBase: () => ({metric() {}, logger: {debug() {}, error() {}}}),
  utils: {accountToSessionMetadata: () => ({}), useMeta: () => undefined},
}))
jest.mock('#/state/shell/onboarding', () => ({
  useOnboardingDispatch: () => () => {},
}))
jest.mock('#/ageAssurance/data', () => ({
  clearAgeAssuranceServerDataForAll: () => {},
  clearAgeAssuranceServerDataForDid: () => {},
}))
jest.mock('#/lib/persisted-query-storage', () => ({
  clearPersistedQueryStorage: () => Promise.resolve(),
}))
jest.mock('#/lib/notifications/notifications', () => ({
  unregisterPushToken: () => Promise.resolve(),
}))
jest.mock('jwt-decode', () => ({jwtDecode: () => ({})}))
jest.mock('../create-account', () => ({
  createSessionBundleAndCreateAccount: () => new Promise(() => {}),
}))

import {Provider, useSessionApi} from '#/state/session'
import {type SessionApiContext} from '#/state/session/types'

function renderProvider(): SessionApiContext {
  let api!: SessionApiContext
  function Probe() {
    api = useSessionApi()
    return null
  }
  render(
    <Provider>
      <Probe />
    </Provider>,
  )
  return api
}

describe('clearing expo-image caches on logout', () => {
  beforeEach(() => {
    mockClearMemoryCache.mockReset().mockResolvedValue(true)
    mockClearDiskCache.mockReset().mockResolvedValue(true)
  })

  it('does not clear image caches on initial render or removeAccount', () => {
    const api = renderProvider()

    expect(mockClearMemoryCache).not.toHaveBeenCalled()
    expect(mockClearDiskCache).not.toHaveBeenCalled()

    act(() => {
      api.removeAccount({did: 'did:plc:removed'} as never)
    })

    expect(mockClearMemoryCache).not.toHaveBeenCalled()
    expect(mockClearDiskCache).not.toHaveBeenCalled()
  })

  it('clears memory and disk caches on logoutCurrentAccount', () => {
    const api = renderProvider()

    act(() => {
      api.logoutCurrentAccount('Settings')
    })

    expect(mockClearMemoryCache).toHaveBeenCalledTimes(1)
    expect(mockClearDiskCache).toHaveBeenCalledTimes(1)
  })

  it('clears memory and disk caches on logoutEveryAccount', () => {
    const api = renderProvider()

    act(() => {
      api.logoutEveryAccount('Settings')
    })

    expect(mockClearMemoryCache).toHaveBeenCalledTimes(1)
    expect(mockClearDiskCache).toHaveBeenCalledTimes(1)
  })

  it('does not throw when image cache clear rejects', () => {
    mockClearMemoryCache.mockRejectedValueOnce(new Error('unavailable'))
    mockClearDiskCache.mockRejectedValueOnce(new Error('unavailable'))
    const api = renderProvider()

    expect(() => {
      act(() => {
        api.logoutCurrentAccount('Settings')
      })
    }).not.toThrow()
  })
})
