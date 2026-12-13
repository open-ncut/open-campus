import {describe, expect, it, jest} from '@jest/globals'
import {setupI18n} from '@lingui/core'

import {CampusXrpcError} from '#/lib/campus-xrpc'
import {
  formatInviteError,
  formatInviteInvalidReason,
} from '#/features/invites/errors'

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
  })
})
