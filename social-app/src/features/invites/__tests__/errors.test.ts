import {describe, expect, it, jest} from '@jest/globals'
import {setupI18n} from '@lingui/core'

import {CampusXrpcError} from '#/lib/campus-xrpc'
import {type ValidateInviteResponse} from '#/features/invites/api'
import {
  formatInvalidInviteCodeError,
  formatInviteError,
  formatInviteInvalidReason,
  MIN_ACCOUNT_PASSWORD_LENGTH,
  prevalidateInviteCode,
} from '#/features/invites/errors'

const mockValidateInvite =
  jest.fn<(code: string, options?: unknown) => Promise<ValidateInviteResponse>>()

jest.mock('#/features/invites/api', () => ({
  validateInvite: (code: string, options?: unknown) =>
    mockValidateInvite(code, options),
}))

jest.mock('#/state/session/network', () => ({
  networkAwareFetch: jest.fn(),
}))

jest.mock('#/state/session', () => ({
  useMaybePdsClient: jest.fn(),
}))

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

describe('invite error formatters', () => {
  it('formats all invite invalid reasons consistently', () => {
    expect(formatInviteInvalidReason(i18n, 'used')).toBe(
      'This invite code has already been used.',
    )
    expect(formatInviteInvalidReason(i18n, 'revoked')).toBe(
      'This invite code has been revoked.',
    )
    expect(formatInviteInvalidReason(i18n, 'expired')).toBe(
      'This invite code has expired.',
    )
    expect(formatInviteInvalidReason(i18n, 'invalid')).toBe(
      'Invalid invite code. Check the code and try again.',
    )
    expect(formatInviteInvalidReason(i18n, undefined)).toBe(
      'Invalid invite code. Check the code and try again.',
    )
  })

  it('maps 429, conflict, and quota XRPC errors to friendly copy', () => {
    expect(
      formatInviteError(
        i18n,
        new CampusXrpcError('slow down', 'RateLimitExceeded', 429),
        'fallback',
      ),
    ).toBe('Too many attempts. Please wait a minute and try again.')

    expect(
      formatInviteError(
        i18n,
        new CampusXrpcError('quota', 'InviteQuotaExceeded', 400),
        'fallback',
      ),
    ).toBe('Monthly invite quota exceeded.')

    expect(
      formatInviteError(
        i18n,
        new CampusXrpcError('expired', 'InviteExpired', 409),
        'fallback',
      ),
    ).toBe('Expired invite codes cannot be revoked.')

    expect(
      formatInviteError(
        i18n,
        new CampusXrpcError('cannot revoke', 'InviteCannotRevoke', 409),
        'fallback',
      ),
    ).toBe('This invite code cannot be revoked.')

    expect(formatInviteError(i18n, new Error('raw'), 'fallback')).toBe(
      'fallback',
    )
    expect(formatInviteError(i18n, new Error('raw'))).toBe(
      'Unable to validate this invite code right now. Check your connection and try again.',
    )
    expect(
      formatInviteError(
        i18n,
        new CampusXrpcError('invalid', 'InvalidInviteCode', 400),
      ),
    ).toBe(formatInvalidInviteCodeError(i18n))
    expect(MIN_ACCOUNT_PASSWORD_LENGTH).toBe(8)
  })

  it('prevalidates empty, invalid, valid, and network-failed invite codes', async () => {
    mockValidateInvite.mockReset()
    await expect(prevalidateInviteCode(i18n, '   ')).resolves.toBe(
      'Please enter your invite code.',
    )
    expect(mockValidateInvite).not.toHaveBeenCalled()

    mockValidateInvite.mockResolvedValueOnce({valid: false, reason: 'used'})
    await expect(
      prevalidateInviteCode(i18n, ' OC-USED-0000 ', {
        serviceUrl: 'https://campus.example',
      }),
    ).resolves.toBe('This invite code has already been used.')
    expect(mockValidateInvite).toHaveBeenCalledWith('OC-USED-0000', {
      serviceUrl: 'https://campus.example',
    })

    mockValidateInvite.mockResolvedValueOnce({valid: true})
    await expect(prevalidateInviteCode(i18n, 'OC-OK-1111')).resolves.toBeNull()

    mockValidateInvite.mockRejectedValueOnce(new Error('offline'))
    await expect(prevalidateInviteCode(i18n, 'OC-NET-2222')).resolves.toBe(
      'Unable to validate this invite code right now. Check your connection and try again.',
    )
  })
})
