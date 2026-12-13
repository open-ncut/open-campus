import {createElement as mockCreateElement, type ReactNode} from 'react'
import {
  Pressable as mockPressable,
  Text as mockText,
  View as mockView,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {render, screen} from '@testing-library/react-native'

import {CampusSplashLanding} from '#/components/auth/CampusSplashLanding'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

let mockInviteCodeRequired = false

jest.mock('#/state/queries/service', () => ({
  useInviteCodeRequired: () => mockInviteCodeRequired,
}))

jest.mock('#/lib/haptics', () => ({
  useHaptics: () => ({
    tap: jest.fn(),
  }),
}))

jest.mock('#/components/auth/CampusAuthShell', () => ({
  CampusAuthShell: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, {testID: 'mockAuthShell'}, children),
}))

jest.mock('#/alf', () => {
  const atoms = new Proxy({}, {get: () => ({})})
  const theme = {
    name: 'light',
    atoms: new Proxy({}, {get: () => ({})}),
  }
  return {
    atoms,
    useTheme: () => theme,
  }
})

jest.mock('#/components/Button', () => ({
  Button: ({
    children,
    label,
    accessibilityHint,
    testID,
    onPress,
  }: {
    children: ReactNode
    label: string
    accessibilityHint?: string
    testID?: string
    onPress?: () => void
  }) =>
    mockCreateElement(
      mockPressable,
      {accessibilityLabel: label, accessibilityHint, testID, onPress},
      children,
    ),
  ButtonText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

jest.mock('#/components/Typography', () => ({
  H1: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
  P: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
  Text: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

function renderSplash() {
  return render(
    <I18nProvider i18n={i18n}>
      <CampusSplashLanding
        onPressSignin={jest.fn()}
        onPressCreateAccount={jest.fn()}
      />
    </I18nProvider>,
  )
}

describe('CampusSplashLanding', () => {
  it('omits invite copy when inviteCodeRequired is false', () => {
    mockInviteCodeRequired = false
    renderSplash()

    expect(screen.queryByText('Have an invite code?')).toBeNull()
    expect(screen.queryByText('Create account with invite')).toBeNull()
    expect(screen.getByText('Create account')).toBeTruthy()
    expect(screen.getByTestId('createAccountButton').props).toMatchObject({
      accessibilityLabel: 'Create account',
      accessibilityHint: 'Opens flow to create an Open Campus account',
    })
  })

  it('shows invite copy when inviteCodeRequired is true', () => {
    mockInviteCodeRequired = true
    renderSplash()

    expect(screen.getByText('Have an invite code?')).toBeTruthy()
    expect(screen.getByText('Create account with invite')).toBeTruthy()
    expect(screen.getByTestId('createAccountButton').props).toMatchObject({
      accessibilityLabel: 'Create account with invite',
      accessibilityHint:
        'Opens flow to create an Open Campus account with an invite code',
    })
  })
})
