import {type GestureResponderEvent} from 'react-native'
import {act, renderHook} from '@testing-library/react-native'

import {BSKY_APP_HOST} from '#/lib/strings/url-helpers'
import {useLink} from '#/components/Link'

const mockDispatch = jest.fn()
const mockOpenLink = jest.fn()
const mockGroupChatJoinIntent = jest.fn()
const mockOpenWarning = jest.fn()

jest.mock('#/env', () => ({
  ...jest.requireActual('#/env'),
  IS_NATIVE: true,
  IS_WEB: false,
  OPEN_CAMPUS_CLOSED: true,
}))

jest.mock('#/lib/sharing', () => ({
  shareUrl: jest.fn(),
}))

jest.mock('#/alf', () => ({
  atoms: {},
  flatten: (s: unknown) => s ?? {},
  useTheme: () => ({atoms: {text_link: {}, bg: {}}}),
  web: (s: unknown) => s,
}))

jest.mock('#/components/Button', () => ({
  Button: () => null,
  useButtonContext: () => ({}),
}))

jest.mock('#/components/PeekMenu', () => ({}))

jest.mock('#/state/preferences/in-app-browser', () => ({
  useInAppBrowser: () => undefined,
}))

jest.mock('#/lib/hooks/useNavigationDeduped', () => ({
  useNavigationDeduped: () => ({
    dispatch: mockDispatch,
    getState: () => ({routeNames: ['Home']}),
    getParent: () => undefined,
  }),
}))

jest.mock('#/lib/hooks/useOpenLink', () => ({
  useOpenLink: () => mockOpenLink,
}))

jest.mock('#/lib/hooks/useIntentHandler', () => ({
  useGroupChatJoinIntent: () => mockGroupChatJoinIntent,
}))

jest.mock('#/components/dialogs/Context', () => ({
  useGlobalDialogsControlContext: () => ({
    linkWarningDialogControl: {open: mockOpenWarning},
  }),
}))

beforeEach(() => {
  jest.clearAllMocks()
})

it('opens an in-app route externally without navigating when external is true', () => {
  const {result} = renderHook(() =>
    useLink({
      to: '/support/tos',
      displayText: 'Terms of Service',
      external: true,
    }),
  )

  expect(result.current.isExternal).toBe(true)
  expect(result.current.href).toBe(`${BSKY_APP_HOST}/support/tos`)

  act(() => {
    result.current.onPress({} as GestureResponderEvent)
  })

  expect(mockOpenWarning).not.toHaveBeenCalled()
  expect(mockDispatch).not.toHaveBeenCalled()
  expect(mockOpenLink).toHaveBeenCalledWith(
    `${BSKY_APP_HOST}/support/tos`,
    undefined,
    undefined,
  )
})

it('still navigates in-app for the same route when external is not set', () => {
  const {result} = renderHook(() =>
    useLink({
      to: `${BSKY_APP_HOST}/support/tos`,
      displayText: 'Terms of Service',
    }),
  )

  expect(result.current.isExternal).toBe(false)
  expect(result.current.href).toBe('/support/tos')

  act(() => {
    result.current.onPress({} as GestureResponderEvent)
  })

  expect(mockOpenLink).not.toHaveBeenCalled()
  expect(mockDispatch).toHaveBeenCalled()
})
