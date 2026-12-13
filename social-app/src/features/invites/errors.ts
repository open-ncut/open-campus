import {type I18n} from '@lingui/core'
import {msg} from '@lingui/core/macro'

import {CampusXrpcError} from '#/lib/campus-xrpc'

export function formatInviteInvalidReason(i18n: I18n, reason?: string): string {
  switch (reason) {
    case 'used':
      return i18n._(msg`This invite code has already been used.`)
    case 'revoked':
      return i18n._(msg`This invite code has been revoked.`)
    case 'expired':
      return i18n._(msg`This invite code has expired.`)
    default:
      return i18n._(msg`Invalid invite code. Check the code and try again.`)
  }
}

export function formatInviteError(
  i18n: I18n,
  err: unknown,
  fallback: string,
): string {
  if (err instanceof CampusXrpcError) {
    if (err.status === 429 || err.code === 'RateLimitExceeded') {
      return i18n._(msg`Too many attempts. Please wait a minute and try again.`)
    }
    switch (err.code) {
      case 'InviteQuotaExceeded':
        return i18n._(msg`Monthly invite quota exceeded.`)
      case 'InviteAlreadyUsed':
        return i18n._(
          msg`This invite code has already been used and cannot be revoked.`,
        )
      case 'InviteAlreadyRevoked':
        return i18n._(msg`This invite code has already been revoked.`)
      case 'InviteExpired':
        return i18n._(msg`Expired invite codes cannot be revoked.`)
      case 'InviteCannotRevoke':
        return i18n._(msg`This invite code cannot be revoked.`)
      case 'InvalidInviteCode':
        return i18n._(msg`Invalid invite code or it has expired.`)
      default:
        break
    }
    if (err.message) {
      return err.message
    }
  }
  return fallback
}
