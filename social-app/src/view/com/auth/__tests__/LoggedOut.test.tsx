import {createElement as mockCreateElement} from 'react'
import {Text as mockText} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {render, screen} from '@testing-library/react-native'

import {
  getInitialScreenState,
  LoggedOut,
  LoggedOutScreenState,
} from '#/view/com/auth/LoggedOut'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})
function renderLoggedOut() {
  return render(
    <I18nProvider i18n={i18n}>
      <LoggedOut />
    </I18nProvider>,
  )
}

let mockRequestedAccountSwitchTo: string | undefined

jest.mock('react-native-safe-area-context', () => ({
  useSafeAreaInsets: () => ({top: 0, bottom: 0, left: 0, right: 0}),
}))
jest.mock('#/lib/custom-animations/PressableScale', () => ({
  PressableScale: () => null,
}))
jest.mock('#/state/shell/minimal-mode', () => ({
  useEnableMinimalShellMode: () => {},
}))
jest.mock('#/state/shell/landing', () => ({
  useSetActiveLanding: () => jest.fn(),
}))
jest.mock('#/state/shell/logged-out', () => ({
  useLoggedOutView: () => ({
    requestedAccountSwitchTo: mockRequestedAccountSwitchTo,
  }),
  useLoggedOutViewControls: () => ({
    clearRequestedAccount: jest.fn(),
  }),
}))
jest.mock('#/alf', () => {
  const atoms = new Proxy({}, {get: () => ({})})
  const theme = {
    name: 'light',
    palette: new Proxy({}, {get: () => '#000'}),
    atoms: new Proxy({}, {get: () => ({})}),
  }
  return {
    atoms,
    native: (v: unknown) => v,
    tokens: {space: {xl: 20}},
    useTheme: () => theme,
  }
})
jest.mock('#/components/Button', () => ({
  Button: () => null,
  ButtonIcon: () => null,
}))
jest.mock('#/components/icons/Times', () => ({
  TimesLarge_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/analytics', () => ({
  useAnalytics: () => ({metric: jest.fn()}),
}))
jest.mock('#/view/com/util/ErrorBoundary', () => ({
  ErrorBoundary: ({children}: {children: unknown}) => children,
}))
jest.mock('#/screens/Login', () => ({
  Login: () => mockCreateElement(mockText, {testID: 'mockLogin'}, 'Login'),
}))
jest.mock('#/screens/Signup', () => ({
  Signup: () => mockCreateElement(mockText, {testID: 'mockSignup'}, 'Signup'),
}))
jest.mock('#/view/com/auth/SplashScreen', () => ({
  SplashScreen: () =>
    mockCreateElement(mockText, {testID: 'mockSplash'}, 'Splash'),
}))

describe('LoggedOut', () => {
  beforeEach(() => {
    mockRequestedAccountSwitchTo = undefined
  })

  it('falls back to login/create-account for starterpack and groupchat', () => {
    expect(getInitialScreenState('starterpack')).toBe(
      LoggedOutScreenState.S_LoginOrCreateAccount,
    )
    expect(getInitialScreenState('groupchat')).toBe(
      LoggedOutScreenState.S_LoginOrCreateAccount,
    )

    mockRequestedAccountSwitchTo = 'starterpack'
    const first = renderLoggedOut()
    expect(screen.getByTestId('mockSplash')).toBeTruthy()
    first.unmount()

    mockRequestedAccountSwitchTo = 'groupchat'
    renderLoggedOut()
    expect(screen.getByTestId('mockSplash')).toBeTruthy()
  })

  it('preserves standard login and create-account entry states', async () => {
    expect(getInitialScreenState(undefined)).toBe(
      LoggedOutScreenState.S_LoginOrCreateAccount,
    )
    expect(getInitialScreenState('new')).toBe(
      LoggedOutScreenState.S_CreateAccount,
    )
    expect(getInitialScreenState('none')).toBe(LoggedOutScreenState.S_Login)
    expect(getInitialScreenState('did:plc:alice123')).toBe(
      LoggedOutScreenState.S_Login,
    )

    mockRequestedAccountSwitchTo = 'new'
    const signupRender = renderLoggedOut()
    expect(await screen.findByTestId('mockSignup')).toBeTruthy()
    signupRender.unmount()

    mockRequestedAccountSwitchTo = 'did:plc:alice123'
    renderLoggedOut()
    expect(await screen.findByTestId('mockLogin')).toBeTruthy()
  })
})
