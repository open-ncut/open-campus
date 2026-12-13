import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {act, renderHook} from '@testing-library/react-native'

import {
  createInitialState,
  SignupStep,
  useSubmitSignup,
} from '#/screens/Signup/state'
import {
  clearPendingInviteCode,
  peekPendingInviteCode,
  setPendingInviteCode,
} from '#/features/invites/pending-invite'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

const mockCreateAccount = jest.fn()
const mockOnboardingDispatch = jest.fn()
const mockClearShareCardId = jest.fn()
const mockMatchXrpcError = jest.fn()

jest.mock('#/state/session', () => ({
  useSessionApi: () => ({
    createAccount: mockCreateAccount,
  }),
}))

jest.mock('#/state/shell', () => ({
  useOnboardingDispatch: () => mockOnboardingDispatch,
}))

jest.mock('#/analytics', () => ({
  useAnalytics: () => ({
    metric: jest.fn(),
    logger: {
      debug: jest.fn(),
      error: jest.fn(),
    },
  }),
}))

jest.mock('#/features/shareCard/attribution', () => ({
  getShareCardId: () => undefined,
  clearShareCardId: () => mockClearShareCardId(),
}))

jest.mock('#/lib/xrpc-error', () => ({
  matchXrpcError: (...args: unknown[]) => mockMatchXrpcError(...args),
}))

describe('pending invite store and signup state', () => {
  beforeEach(() => {
    clearPendingInviteCode()
    mockCreateAccount.mockReset()
    mockOnboardingDispatch.mockReset()
    mockClearShareCardId.mockReset()
    mockMatchXrpcError.mockReset()
  })

  it('trims pending invite codes and ignores empty values', () => {
    expect(peekPendingInviteCode()).toBeUndefined()

    setPendingInviteCode('  OC-7K9M-2P4Q-8R3T  ')
    expect(peekPendingInviteCode()).toBe('OC-7K9M-2P4Q-8R3T')

    setPendingInviteCode('   ')
    expect(peekPendingInviteCode()).toBeUndefined()

    setPendingInviteCode('OC-1111-2222-3333')
    clearPendingInviteCode()
    expect(peekPendingInviteCode()).toBeUndefined()
  })

  it('initializes signup state inviteCode from pending invite store without clearing it', () => {
    expect(createInitialState().inviteCode).toBe('')

    setPendingInviteCode('  OC-7K9M-2P4Q-8R3T ')
    const state = createInitialState()
    expect(state.inviteCode).toBe('OC-7K9M-2P4Q-8R3T')
    expect(peekPendingInviteCode()).toBe('OC-7K9M-2P4Q-8R3T')
  })

  it('clears pending invite code after successful account creation', async () => {
    setPendingInviteCode('OC-7K9M-2P4Q-8R3T')
    mockCreateAccount.mockResolvedValueOnce(undefined)

    const {result} = renderHook(() => useSubmitSignup(), {
      wrapper: ({children}) => (
        <I18nProvider i18n={i18n}>{children}</I18nProvider>
      ),
    })

    const state = {
      ...createInitialState(),
      serviceDescription: {
        did: 'did:web:campus.local' as const,
        availableUserDomains: ['campus.local'],
        inviteCodeRequired: true,
      },
      email: 'alice@example.com',
      password: 'strong-password-123',
      handle: 'alice',
      userDomain: 'campus.local',
      dateOfBirth: new Date('2000-01-01T00:00:00Z'),
      activeStep: SignupStep.HANDLE,
    }
    const dispatch = jest.fn()

    await act(async () => {
      await result.current(state, dispatch)
    })

    expect(mockCreateAccount).toHaveBeenCalledWith(
      expect.objectContaining({
        inviteCode: 'OC-7K9M-2P4Q-8R3T',
      }),
      expect.any(Object),
    )
    expect(peekPendingInviteCode()).toBeUndefined()
    expect(mockOnboardingDispatch).toHaveBeenCalledWith({type: 'start'})
  })

  it('keeps pending invite code when account creation fails so retries keep it', async () => {
    setPendingInviteCode('OC-7K9M-2P4Q-8R3T')
    mockCreateAccount.mockRejectedValueOnce(new Error('InvalidInviteCode'))
    mockMatchXrpcError.mockReturnValueOnce('InvalidInviteCode')

    const {result} = renderHook(() => useSubmitSignup(), {
      wrapper: ({children}) => (
        <I18nProvider i18n={i18n}>{children}</I18nProvider>
      ),
    })

    const state = {
      ...createInitialState(),
      serviceDescription: {
        did: 'did:web:campus.local' as const,
        availableUserDomains: ['campus.local'],
        inviteCodeRequired: true,
      },
      email: 'alice@example.com',
      password: 'strong-password-123',
      handle: 'alice',
      userDomain: 'campus.local',
      dateOfBirth: new Date('2000-01-01T00:00:00Z'),
      activeStep: SignupStep.HANDLE,
    }
    const dispatch = jest.fn()

    await act(async () => {
      await result.current(state, dispatch)
    })

    expect(peekPendingInviteCode()).toBe('OC-7K9M-2P4Q-8R3T')
    expect(mockOnboardingDispatch).not.toHaveBeenCalled()
  })

  it('omits inviteCode when inviteCodeRequired is false', async () => {
    setPendingInviteCode('OC-7K9M-2P4Q-8R3T')
    mockCreateAccount.mockResolvedValueOnce(undefined)

    const {result} = renderHook(() => useSubmitSignup(), {
      wrapper: ({children}) => (
        <I18nProvider i18n={i18n}>{children}</I18nProvider>
      ),
    })

    const state = {
      ...createInitialState(),
      serviceDescription: {
        did: 'did:web:campus.local' as const,
        availableUserDomains: ['campus.local'],
        inviteCodeRequired: false,
      },
      email: 'alice@example.com',
      password: 'strong-password-123',
      handle: 'alice',
      userDomain: 'campus.local',
      dateOfBirth: new Date('2000-01-01T00:00:00Z'),
      activeStep: SignupStep.HANDLE,
    }

    await act(async () => {
      await result.current(state, jest.fn())
    })

    expect(mockCreateAccount).toHaveBeenCalledWith(
      expect.objectContaining({
        inviteCode: undefined,
      }),
      expect.any(Object),
    )
  })
})
