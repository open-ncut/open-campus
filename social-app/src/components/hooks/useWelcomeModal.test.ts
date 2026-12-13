import {act, renderHook} from '@testing-library/react-native'

const {useWelcomeModal} = jest.requireActual<
  typeof import('./useWelcomeModal')
>('./useWelcomeModal.ts')

let mockShowLoggedOut = false
let mockOpenCampusClosed = false
jest.mock('#/env', () => ({
  IS_WEB: true,
  get OPEN_CAMPUS_CLOSED() {
    return mockOpenCampusClosed
  },
}))
jest.mock('#/state/session', () => ({useSession: () => ({hasSession: false})}))
jest.mock('#/state/shell/logged-out', () => ({
  useLoggedOutView: () => ({showLoggedOut: mockShowLoggedOut}),
}))

afterEach(() => {
  mockShowLoggedOut = false
  mockOpenCampusClosed = false
  jest.useRealTimers()
})

it('cancels the pending welcome dialog when signup opens', () => {
  jest.useFakeTimers()
  const storage = new Map<string, string>()
  Object.defineProperties(window, {
    location: {configurable: true, value: new URL('http://localhost/')},
    localStorage: {
      configurable: true,
      value: {
        getItem: (key: string) => storage.get(key) ?? null,
        setItem: (key: string, value: string) => storage.set(key, value),
      },
    },
  })
  const {result, rerender} = renderHook(useWelcomeModal)
  mockShowLoggedOut = true
  rerender({})
  act(() => jest.advanceTimersByTime(1000))
  expect(result.current.isOpen).toBe(false)
  expect(localStorage.getItem('welcomeModalShown')).toBeNull()

  mockShowLoggedOut = false
  rerender({})
  act(() => jest.advanceTimersByTime(1000))
  expect(result.current.isOpen).toBe(true)
  expect(localStorage.getItem('welcomeModalShown')).toBe('true')
})

it('does not open the welcome dialog in closed mode', () => {
  jest.useFakeTimers()
  mockOpenCampusClosed = true
  const storage = new Map<string, string>()
  Object.defineProperties(window, {
    location: {configurable: true, value: new URL('http://localhost/')},
    localStorage: {
      configurable: true,
      value: {
        getItem: (key: string) => storage.get(key) ?? null,
        setItem: (key: string, value: string) => storage.set(key, value),
      },
    },
  })

  const {result} = renderHook(useWelcomeModal)
  act(() => jest.advanceTimersByTime(2000))
  expect(result.current.isOpen).toBe(false)
  expect(localStorage.getItem('welcomeModalShown')).toBeNull()

  act(() => result.current.open())
  expect(result.current.isOpen).toBe(false)
})
