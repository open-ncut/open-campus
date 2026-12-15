import {createElement as mockCreateElement, type ReactNode} from 'react'
import {
  Pressable as mockPressable,
  Text as mockText,
  View as mockView,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {fireEvent, render, screen} from '@testing-library/react-native'

import {SplashScreen} from '#/view/com/auth/SplashScreen.web'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

let mockRightNavVisible = true
let mockGtPhone = true
let mockInviteCodeRequired = true
const mockPostAppClipMessage = jest.fn()

jest.mock('#/env', () => ({
  IS_WEB: true,
  OPEN_CAMPUS_CLOSED: true,
}))

jest.mock('#/state/queries/service', () => ({
  useInviteCodeRequired: () => mockInviteCodeRequired,
}))

jest.mock('#/lib/haptics', () => ({
  useHaptics: () => ({
    tap: jest.fn(),
    confirm: jest.fn(),
    error: jest.fn(),
  }),
}))

jest.mock('#/state/shell/logged-out', () => ({
  useLoggedOutViewControls: () => ({
    setShowLoggedOut: jest.fn(),
  }),
}))

jest.mock('#/alf', () => {
  const atoms = new Proxy({}, {get: () => ({})})
  const theme = {
    name: 'light',
    palette: new Proxy(
      {contrast_900: '#232E3E', primary_500: '#006AFF'},
      {
        get: (target, prop) =>
          prop in target ? target[prop as keyof typeof target] : '#000',
      },
    ),
    atoms: new Proxy(
      {text: {color: '#111822'}},
      {
        get: (target, prop) =>
          prop in target ? target[prop as keyof typeof target] : {},
      },
    ),
  }
  return {
    atoms,
    useBreakpoints: () => ({
      gtPhone: mockGtPhone,
      gtMobile: mockRightNavVisible,
      gtTablet: mockRightNavVisible,
    }),
    useLayoutBreakpoints: () => ({
      rightNavVisible: mockRightNavVisible,
      centerColumnOffset: false,
      leftNavMinimal: !mockRightNavVisible,
    }),
    useTheme: () => theme,
    web: (v: unknown) => v,
  }
})

jest.mock('react-native-svg', () => ({
  SvgXml: ({xml}: {xml: string}) =>
    mockCreateElement(mockView, {
      testID: 'mockSvgXml',
      accessibilityLabel: xml.slice(0, 32),
    }),
}))

jest.mock('#/view/com/util/ErrorBoundary', () => ({
  ErrorBoundary: ({children}: {children: ReactNode}) => children,
}))

jest.mock('#/view/icons/Logo', () => ({
  Logo: () => mockCreateElement(mockView, {testID: 'mockLogo'}),
}))

jest.mock('#/view/icons/Logotype', () => ({
  Logotype: () => mockCreateElement(mockView, {testID: 'mockLogotype'}),
}))

jest.mock('#/view/icons/useLogoVariant', () => ({
  useLogoVariant: () => 'default',
}))

jest.mock('#/screens/StarterPack/StarterPackLandingScreen', () => ({
  AppClipOverlay: ({visible}: {visible: boolean}) =>
    visible
      ? mockCreateElement(mockView, {testID: 'mockAppClipOverlay'})
      : null,
  postAppClipMessage: (...args: unknown[]) => mockPostAppClipMessage(...args),
}))

jest.mock('#/components/AppLanguageDropdown', () => ({
  AppLanguageDropdown: () =>
    mockCreateElement(mockView, {testID: 'mockLanguageDropdown'}),
}))

jest.mock('#/components/Button', () => ({
  Button: ({
    children,
    onPress,
    testID,
    label,
    accessibilityHint,
  }: {
    children: ReactNode
    onPress?: () => void
    testID?: string
    label?: string
    accessibilityHint?: string
  }) =>
    mockCreateElement(
      mockPressable,
      {onPress, testID, accessibilityLabel: label, accessibilityHint},
      children,
    ),
  ButtonText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

jest.mock('#/components/icons/Times', () => ({
  TimesLarge_Stroke2_Corner0_Rounded: () =>
    mockCreateElement(mockView, {testID: 'mockTimesIcon'}),
}))

jest.mock('#/components/Layout', () => ({
  Center: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, {testID: 'mockLayoutCenter'}, children),
}))

jest.mock('#/components/Link', () => ({
  InlineLinkText: ({
    children,
    to,
    label,
  }: {
    children: ReactNode
    to: string
    label: string
  }) =>
    mockCreateElement(
      mockText,
      {testID: `footerLink:${to}`, accessibilityLabel: label},
      children,
    ),
}))

jest.mock('#/components/Typography', () => {
  const TextComp = ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children)
  return {H1: TextComp, P: TextComp, Text: TextComp}
})

function renderSplash(props?: {
  onDismiss?: () => void
  onPressSignin?: () => void
  onPressCreateAccount?: () => void
}) {
  const onPressSignin = props?.onPressSignin ?? jest.fn()
  const onPressCreateAccount = props?.onPressCreateAccount ?? jest.fn()
  return {
    onPressSignin,
    onPressCreateAccount,
    ...render(
      <I18nProvider i18n={i18n}>
        <SplashScreen
          onDismiss={props?.onDismiss}
          onPressSignin={onPressSignin}
          onPressCreateAccount={onPressCreateAccount}
        />
      </I18nProvider>,
    ),
  }
}

describe('SplashScreen.web', () => {
  beforeEach(() => {
    mockRightNavVisible = true
    mockGtPhone = true
    mockInviteCodeRequired = true
    mockPostAppClipMessage.mockReset()
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: new URL('http://localhost/'),
    })
  })

  it('renders desktop two-column layout with static visual panel, CTAs, and closed-mode footer', async () => {
    const {onPressCreateAccount, onPressSignin, toJSON} = renderSplash()

    expect(screen.getByTestId('noSessionView')).toBeTruthy()
    expect(screen.getByTestId('signinOrCreateAccount')).toBeTruthy()
    expect(
      screen.getByTestId('splashVisualPanel', {includeHiddenElements: true}),
    ).toBeTruthy()
    expect(
      await screen.findByTestId('mockSvgXml', {includeHiddenElements: true}),
    ).toBeTruthy()
    expect(
      screen.getByTestId('footerLink:/settings/legacy-accounts'),
    ).toBeTruthy()
    expect(screen.getByTestId('footerLink:/support')).toBeTruthy()
    expect(screen.getByTestId('footerLink:/support/privacy')).toBeTruthy()
    expect(screen.getByTestId('footerLink:/support/tos')).toBeTruthy()
    expect(screen.getByTestId('mockLanguageDropdown')).toBeTruthy()
    expect(screen.queryByTestId('mockLogotype')).toBeNull()

    fireEvent.press(screen.getByTestId('createAccountButton'))
    expect(onPressCreateAccount).toHaveBeenCalledTimes(1)

    fireEvent.press(screen.getByTestId('signInButton'))
    expect(onPressSignin).toHaveBeenCalledTimes(1)

    expect(JSON.stringify(toJSON())).not.toMatch(/bluesky/i)
  })

  it('renders single-column layout without visual panel on mobile/tablet', () => {
    mockRightNavVisible = false
    mockGtPhone = false

    renderSplash()

    expect(screen.getByTestId('mockLayoutCenter')).toBeTruthy()
    expect(screen.getByTestId('noSessionView')).toBeTruthy()
    expect(screen.getByTestId('createAccountButton')).toBeTruthy()
    expect(screen.getByTestId('signInButton')).toBeTruthy()
    expect(
      screen.queryByTestId('splashVisualPanel', {includeHiddenElements: true}),
    ).toBeNull()
  })

  it('supports onDismiss and clip=true AppClip overlay', () => {
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: new URL('http://localhost/?clip=true'),
    })
    const onDismiss = jest.fn()

    renderSplash({onDismiss})

    expect(screen.getByTestId('mockAppClipOverlay')).toBeTruthy()
    expect(mockPostAppClipMessage).toHaveBeenCalledWith({action: 'present'})

    fireEvent.press(screen.getByTestId('mockTimesIcon'))
    expect(onDismiss).toHaveBeenCalledTimes(1)
  })
})
