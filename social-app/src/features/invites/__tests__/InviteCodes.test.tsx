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

import {
  type CreateInviteResponse,
  type InviteStatusResponse,
  type RevokeInviteResponse,
} from '#/features/invites/api'
import {InviteCodesScreen} from '#/features/invites/InviteCodesScreen'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

const mockGetInviteStatus = jest.fn<
  Promise<InviteStatusResponse>,
  [unknown, {limit?: number; cursor?: string}?]
>()
const mockCreateInvite = jest.fn<Promise<CreateInviteResponse>, [unknown]>()
const mockRevokeInvite = jest.fn<
  Promise<RevokeInviteResponse>,
  [unknown, string]
>()
const mockCopyToClipboard = jest.fn<Promise<boolean>, [string, string?]>()
const mockToastShow = jest.fn()
const mockOpenPrompt = jest.fn()

jest.mock('#/features/invites/api', () => {
  const actual = jest.requireActual('#/features/invites/api')
  return {
    ...actual,
    getInviteStatus: (
      client: unknown,
      params?: {limit?: number; cursor?: string},
    ) => mockGetInviteStatus(client, params),
    createInvite: (client: unknown) => mockCreateInvite(client),
    revokeInvite: (client: unknown, id: string) => mockRevokeInvite(client, id),
  }
})

jest.mock('#/lib/campus-xrpc', () => {
  const actual = jest.requireActual('#/lib/campus-xrpc')
  return {
    ...actual,
    useCampusXrpc: () => ({
      client: {agent: {did: 'did:plc:alice', fetchHandler: jest.fn()}},
      hasAuth: true,
    }),
  }
})

jest.mock('#/state/session', () => ({
  useSession: () => ({
    hasSession: true,
    currentAccount: {did: 'did:plc:alice'},
  }),
}))

jest.mock('#/features/shared/useCopyToClipboard', () => ({
  useCopyToClipboard: () => mockCopyToClipboard,
}))

jest.mock('#/lib/haptics', () => ({
  useHaptics: () => ({
    tap: jest.fn(),
    confirm: jest.fn(),
    success: jest.fn(),
    error: jest.fn(),
  }),
}))

jest.mock('#/lib/strings/time', () => ({
  formatDateTime: (_i18n: unknown, iso: string) => iso,
}))

jest.mock('#/lib/constants', () => ({
  getOpenCampusWebUrl: (path: string) => `https://campus.example${path}`,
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
    useTheme: () => theme,
  }
})

jest.mock('#/screens/Settings/components/SettingsList', () => ({
  Container: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Group: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Item: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  ItemIcon: () => null,
  ItemText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
  Divider: () => null,
}))

jest.mock('#/components/Layout', () => ({
  Screen: ({children, testID}: {children: ReactNode; testID?: string}) =>
    mockCreateElement(mockView, {testID}, children),
  Content: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Header: {
    Outer: ({children}: {children: ReactNode}) =>
      mockCreateElement(mockView, null, children),
    BackButton: () => null,
    Content: ({children}: {children: ReactNode}) =>
      mockCreateElement(mockView, null, children),
    TitleText: ({children}: {children: ReactNode}) =>
      mockCreateElement(mockText, null, children),
    Slot: () => null,
  },
}))

jest.mock('#/components/Admonition', () => ({
  Admonition: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, {testID: 'mockAdmonition'}, children),
}))

jest.mock('#/components/Loader', () => ({
  Loader: () => mockCreateElement(mockView, {testID: 'mockLoader'}),
}))

jest.mock('#/components/Toast', () => ({
  show: (...args: unknown[]) => mockToastShow(...args),
}))

jest.mock('#/components/Button', () => ({
  Button: ({
    children,
    onPress,
    disabled,
    testID,
    label,
  }: {
    children: ReactNode
    onPress?: () => void
    disabled?: boolean
    testID?: string
    label?: string
  }) =>
    mockCreateElement(
      mockPressable,
      {
        onPress: disabled ? undefined : onPress,
        disabled,
        testID,
        accessibilityLabel: label,
      },
      children,
    ),
  ButtonIcon: () => null,
  ButtonText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

jest.mock('#/components/Typography', () => ({
  Text: ({children, testID}: {children: ReactNode; testID?: string}) =>
    mockCreateElement(mockText, {testID}, children),
}))

jest.mock('#/components/icons/Check', () => ({
  Check_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Plus', () => ({
  PlusLarge_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/SquareBehindSquare4', () => ({
  SquareBehindSquare4_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Ticket', () => ({
  Ticket_Stroke2_Corner0_Rounded: () => null,
}))

jest.mock('#/components/Prompt', () => ({
  usePromptControl: () => ({
    open: () => {
      mockOpenPrompt()
    },
    close: (cb?: () => void) => {
      cb?.()
    },
  }),
  Basic: ({
    title,
    description,
    onConfirm,
    onClose,
    confirmButtonCta,
  }: {
    title: string
    description?: string
    onConfirm: () => void
    onClose?: () => void
    confirmButtonCta?: string
  }) =>
    mockCreateElement(
      mockView,
      {testID: 'confirmModal'},
      mockCreateElement(mockText, null, title),
      description ? mockCreateElement(mockText, null, description) : null,
      mockCreateElement(
        mockPressable,
        {
          testID: 'confirmBtn',
          onPress: () => {
            onConfirm()
            onClose?.()
          },
        },
        mockCreateElement(mockText, null, confirmButtonCta ?? 'Confirm'),
      ),
    ),
}))

function renderScreen() {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {retry: false, gcTime: 0},
    },
  })
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>
        <InviteCodesScreen
          route={{key: 'InviteCodes-1', name: 'InviteCodes'}}
          navigation={{} as never}
        />
      </I18nProvider>
    </QueryClientProvider>,
  )
}

describe('InviteCodesScreen', () => {
  beforeEach(() => {
    mockGetInviteStatus.mockReset()
    mockCreateInvite.mockReset()
    mockRevokeInvite.mockReset()
    mockCopyToClipboard.mockReset()
    mockToastShow.mockReset()
    mockOpenPrompt.mockReset()
  })

  it('requires Prompt.Basic confirmation before revoking an invite code', async () => {
    mockGetInviteStatus.mockResolvedValue({
      period: '2026-12',
      limit: 2,
      remaining: 1,
      codes: [
        {
          id: 'inv-1',
          prefix: 'OC-ABCD',
          createdAt: '2026-12-01T00:00:00Z',
          expiresAt: '2026-12-31T00:00:00Z',
        },
      ],
    })
    mockRevokeInvite.mockResolvedValueOnce({ok: true})

    renderScreen()

    await waitFor(() => {
      expect(screen.getByTestId('revokeInviteButton:inv-1')).toBeTruthy()
    })

    fireEvent.press(screen.getByTestId('revokeInviteButton:inv-1'))

    expect(mockOpenPrompt).toHaveBeenCalledTimes(1)
    expect(mockRevokeInvite).not.toHaveBeenCalled()

    fireEvent.press(screen.getByTestId('confirmBtn'))

    await waitFor(() => {
      expect(mockRevokeInvite).toHaveBeenCalledWith(expect.anything(), 'inv-1')
    })
    expect(mockToastShow).toHaveBeenCalledWith('Invite code revoked', {
      type: 'success',
    })
  })

  it('creates an invite code and copies code and link via shared clipboard helper', async () => {
    mockGetInviteStatus.mockResolvedValue({
      period: '2026-12',
      limit: 2,
      remaining: 2,
      codes: [],
    })
    mockCreateInvite.mockResolvedValueOnce({
      id: 'inv-2',
      code: 'OC-7K9M-2P4Q-8R3T',
      prefix: 'OC-7K9M',
      expiresAt: '2026-12-31T00:00:00Z',
      remaining: 1,
    })
    mockCopyToClipboard.mockResolvedValue(true)

    renderScreen()

    await waitFor(() => {
      expect(screen.getByTestId('createInviteButton')).toBeTruthy()
    })

    fireEvent.press(screen.getByTestId('createInviteButton'))

    await waitFor(() => {
      expect(screen.getByTestId('createdInviteCard')).toBeTruthy()
    })
    expect(screen.getByTestId('createdInviteCodeText').props.children).toBe(
      'OC-7K9M-2P4Q-8R3T',
    )

    fireEvent.press(screen.getByTestId('copyInviteCodeButton'))
    await waitFor(() => {
      expect(mockCopyToClipboard).toHaveBeenCalledWith(
        'OC-7K9M-2P4Q-8R3T',
        'Invite code copied',
      )
      expect(screen.getByText('Copied')).toBeTruthy()
    })

    fireEvent.press(screen.getByTestId('copyInviteLinkButton'))
    expect(mockCopyToClipboard).toHaveBeenCalledWith(
      'https://campus.example/invite/OC-7K9M-2P4Q-8R3T',
      'Invite link copied',
    )
  })

  it('shows error admonition with retry when loading status fails', async () => {
    mockGetInviteStatus
      .mockRejectedValueOnce(new Error('network'))
      .mockResolvedValueOnce({
        period: '2026-12',
        limit: 2,
        remaining: 2,
        codes: [],
      })

    renderScreen()

    await waitFor(() => {
      expect(screen.getByTestId('retryInviteStatusButton')).toBeTruthy()
    })
    expect(screen.getByTestId('mockAdmonition')).toBeTruthy()

    fireEvent.press(screen.getByTestId('retryInviteStatusButton'))

    await waitFor(() => {
      expect(screen.getByTestId('createInviteButton')).toBeTruthy()
    })
    expect(mockGetInviteStatus).toHaveBeenCalledTimes(2)
  })

  it('retains multiple issued secrets, hides revoke on admin/expired codes, and paginates', async () => {
    mockGetInviteStatus
      .mockResolvedValueOnce({
        period: '2026-12',
        limit: 2,
        remaining: 2,
        cursor: 'cursor-2',
        codes: [
          {
            id: 'inv-admin',
            prefix: 'OC-ADMN',
            origin: 'admin',
            status: 'active',
            canRevoke: false,
            createdAt: '2026-12-01T00:00:00Z',
            expiresAt: '2026-12-31T00:00:00Z',
          },
          {
            id: 'inv-exp',
            prefix: 'OC-EXPD',
            origin: 'user',
            status: 'expired',
            canRevoke: false,
            createdAt: '2026-11-01T00:00:00Z',
            expiresAt: '2026-12-01T00:00:00Z',
          },
        ],
      })
      .mockResolvedValueOnce({
        period: '2026-12',
        limit: 2,
        remaining: 2,
        codes: [
          {
            id: 'inv-user-2',
            prefix: 'OC-USER',
            origin: 'user',
            status: 'active',
            canRevoke: true,
            createdAt: '2026-12-02T00:00:00Z',
            expiresAt: '2027-01-01T00:00:00Z',
          },
        ],
      })
      .mockResolvedValue({
        period: '2026-12',
        limit: 2,
        remaining: 1,
        codes: [
          {
            id: 'inv-admin',
            prefix: 'OC-ADMN',
            origin: 'admin',
            status: 'active',
            canRevoke: false,
            createdAt: '2026-12-01T00:00:00Z',
            expiresAt: '2026-12-31T00:00:00Z',
          },
        ],
      })

    mockCreateInvite
      .mockResolvedValueOnce({
        id: 'new-1',
        code: 'OC-1111-2222-3333',
        prefix: 'OC-1111',
        expiresAt: '2027-01-10T00:00:00Z',
        remaining: 1,
      })
      .mockResolvedValueOnce({
        id: 'new-2',
        code: 'OC-4444-5555-6666',
        prefix: 'OC-4444',
        expiresAt: '2027-01-10T00:00:00Z',
        remaining: 0,
      })

    renderScreen()

    await waitFor(() => {
      expect(screen.getByTestId('loadMoreInviteCodesButton')).toBeTruthy()
    })
    expect(screen.queryByTestId('revokeInviteButton:inv-admin')).toBeNull()
    expect(screen.queryByTestId('revokeInviteButton:inv-exp')).toBeNull()
    expect(screen.getByText('Admin issued')).toBeTruthy()

    fireEvent.press(screen.getByTestId('loadMoreInviteCodesButton'))
    await waitFor(() => {
      expect(screen.getByTestId('revokeInviteButton:inv-user-2')).toBeTruthy()
    })

    fireEvent.press(screen.getByTestId('createInviteButton'))
    await waitFor(() => {
      expect(screen.getByText('OC-1111-2222-3333')).toBeTruthy()
    })

    fireEvent.press(screen.getByTestId('createInviteButton'))
    await waitFor(() => {
      expect(screen.getByText('OC-4444-5555-6666')).toBeTruthy()
    })
    expect(screen.getByText('OC-1111-2222-3333')).toBeTruthy()
  })
})
