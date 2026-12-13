import {createElement as mockCreateElement, type ReactNode} from 'react'
import {
  Pressable as mockPressable,
  Text as mockText,
  View as mockView,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {QueryClient, QueryClientProvider} from '@tanstack/react-query'
import {fireEvent, render, screen, waitFor} from '@testing-library/react-native'

import {CampusXrpcError} from '#/lib/campus-xrpc'
import {type ValidateInviteResponse} from '#/features/invites/api'
import {InviteLandingScreen} from '#/features/invites/InviteLandingScreen'
import {
  clearPendingInviteCode,
  peekPendingInviteCode,
  setPendingInviteCode,
} from '#/features/invites/pending-invite'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

const mockValidateInvite = jest.fn<
  Promise<ValidateInviteResponse>,
  [string, unknown?]
>()
const mockRequestSwitchToAccount = jest.fn()

jest.mock('#/features/invites/api', () => ({
  validateInvite: (code: string, options?: unknown) =>
    mockValidateInvite(code, options),
}))

jest.mock('#/lib/campus-xrpc', () => {
  const actual = jest.requireActual('#/lib/campus-xrpc')
  return {
    ...actual,
    useCampusXrpc: () => ({client: null, hasAuth: false}),
  }
})

jest.mock('#/state/session', () => ({
  useSession: () => ({hasSession: false, currentAccount: undefined}),
  useMaybePdsClient: () => null,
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
    requestSwitchToAccount: mockRequestSwitchToAccount,
    setShowLoggedOut: jest.fn(),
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
    palette: new Proxy(
      {primary_500: '#006AFF'},
      {
        get: (target, prop) =>
          prop in target ? target[prop as keyof typeof target] : '#000',
      },
    ),
    atoms: new Proxy({}, {get: () => ({})}),
  }
  return {
    atoms,
    useTheme: () => theme,
  }
})

jest.mock('#/components/Layout', () => ({
  Screen: ({children, testID}: {children: ReactNode; testID?: string}) =>
    mockCreateElement(mockView, {testID}, children),
}))

jest.mock('#/components/Admonition', () => ({
  Admonition: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, {testID: 'mockAdmonition'}, children),
}))

jest.mock('#/components/Loader', () => ({
  Loader: () => mockCreateElement(mockView, {testID: 'mockLoader'}),
}))

jest.mock('#/components/Button', () => ({
  Button: ({
    children,
    onPress,
    testID,
    label,
  }: {
    children: ReactNode
    onPress?: () => void
    testID?: string
    label?: string
  }) =>
    mockCreateElement(
      mockPressable,
      {onPress, testID, accessibilityLabel: label},
      children,
    ),
  ButtonText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

jest.mock('#/components/Typography', () => {
  const TextComp = ({
    children,
    testID,
  }: {
    children: ReactNode
    testID?: string
  }) => mockCreateElement(mockText, {testID}, children)
  return {H1: TextComp, P: TextComp, Text: TextComp}
})

function renderLanding(code: string) {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: 0,
      },
    },
  })
  const route = {
    key: 'InviteLanding-1',
    name: 'InviteLanding' as const,
    params: {code},
  }
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>
        <InviteLandingScreen route={route} navigation={{} as never} />
      </I18nProvider>
    </QueryClientProvider>,
  )
}

describe('InviteLandingScreen', () => {
  beforeEach(() => {
    mockValidateInvite.mockReset()
    mockRequestSwitchToAccount.mockReset()
    clearPendingInviteCode()
  })

  it('validates the code and hands off to signup with pending invite code set', async () => {
    mockValidateInvite.mockResolvedValueOnce({valid: true})

    renderLanding('OC-7K9M-2P4Q-8R3T')

    expect(screen.getByTestId('inviteLandingLoading')).toBeTruthy()
    expect(mockValidateInvite).toHaveBeenCalledWith('OC-7K9M-2P4Q-8R3T', {
      client: null,
    })

    await waitFor(() => {
      expect(screen.getByTestId('inviteLandingValid')).toBeTruthy()
    })

    expect(screen.getByText('Join Open Campus')).toBeTruthy()
    expect(screen.getByTestId('inviteLandingCode').props.children).toBe(
      'OC-7K9M-2P4Q-8R3T',
    )

    fireEvent.press(screen.getByTestId('inviteCreateAccountButton'))

    expect(peekPendingInviteCode()).toBe('OC-7K9M-2P4Q-8R3T')
    expect(mockRequestSwitchToAccount).toHaveBeenCalledWith({
      requestedAccount: 'new',
    })
  })

  it.each([
    ['invalid' as const, 'Invalid invite code. Check the code and try again.'],
    ['used' as const, 'This invite code has already been used.'],
    ['revoked' as const, 'This invite code has been revoked.'],
    ['expired' as const, 'This invite code has expired.'],
  ])(
    'shows clear reason for %s invite and offers return to sign in',
    async (reason, expectedText) => {
      mockValidateInvite.mockResolvedValueOnce({valid: false, reason})

      renderLanding('OC-BAD-CODE-0000')

      await waitFor(() => {
        expect(screen.getByTestId('inviteLandingInvalid')).toBeTruthy()
      })

      expect(screen.getByTestId('inviteLandingReason').props.children).toBe(
        expectedText,
      )
      expect(screen.queryByTestId('inviteCreateAccountButton')).toBeNull()

      fireEvent.press(screen.getByTestId('inviteBackToSignInButton'))

      expect(peekPendingInviteCode()).toBeUndefined()
      expect(mockRequestSwitchToAccount).toHaveBeenCalledWith({
        requestedAccount: 'none',
      })
    },
  )

  it('clears pending invite code when switching directly to sign in from valid invite', async () => {
    setPendingInviteCode('OC-STALE-CODE-0000')
    mockValidateInvite.mockResolvedValueOnce({valid: true})

    renderLanding('OC-7K9M-2P4Q-8R3T')

    await waitFor(() => {
      expect(screen.getByTestId('inviteSignInButton')).toBeTruthy()
    })

    fireEvent.press(screen.getByTestId('inviteSignInButton'))

    expect(peekPendingInviteCode()).toBeUndefined()
    expect(mockRequestSwitchToAccount).toHaveBeenCalledWith({
      requestedAccount: 'none',
    })
  })

  it('shows rate-limit friendly message when validation hits 429', async () => {
    mockValidateInvite.mockRejectedValueOnce(
      new CampusXrpcError('Too many requests', 'RateLimitExceeded', 429),
    )

    renderLanding('OC-7K9M-2P4Q-8R3T')

    await waitFor(() => {
      expect(screen.getByTestId('inviteLandingError')).toBeTruthy()
    })
    expect(screen.getByTestId('mockAdmonition').props.children).toBe(
      'Too many attempts. Please wait a minute and try again.',
    )
  })

  it('shows error admonition with Retry button when validation fails and recovers on retry', async () => {
    mockValidateInvite
      .mockRejectedValueOnce(new Error('network'))
      .mockResolvedValueOnce({valid: true})

    renderLanding('OC-7K9M-2P4Q-8R3T')

    await waitFor(() => {
      expect(screen.getByTestId('inviteLandingError')).toBeTruthy()
    })
    expect(screen.getByTestId('mockAdmonition')).toBeTruthy()

    fireEvent.press(screen.getByTestId('inviteRetryButton'))

    await waitFor(() => {
      expect(screen.getByTestId('inviteLandingValid')).toBeTruthy()
    })
    expect(mockValidateInvite).toHaveBeenCalledTimes(2)
  })
})
