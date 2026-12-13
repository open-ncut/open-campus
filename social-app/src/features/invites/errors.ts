import {LexError} from '@atproto/lex'
import {type I18n} from '@lingui/core'
import {msg} from '@lingui/core/macro'

import {type CampusXrpcClient, CampusXrpcError} from '#/lib/campus-xrpc'
import {validateInvite} from './api'

export const MIN_ACCOUNT_PASSWORD_LENGTH = 8

export function getEmptyInviteCodeError(
  i18n: I18n,
  inviteCode: string,
): string | null {
  return inviteCode.trim()
    ? null
    : i18n._(msg`Please enter your invite code.`)
}

export function formatInvalidInviteCodeError(i18n: I18n): string {
  return i18n._(msg`Invalid invite code or it has expired.`)
}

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
  fallback?: string,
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
        return formatInvalidInviteCodeError(i18n)
      default:
        break
    }
    if (err.message) {
      return err.message
    }
  }
  if (err instanceof LexError && err.error === 'InvalidInviteCode') {
    return formatInvalidInviteCodeError(i18n)
  }
  return (
    fallback ??
    i18n._(
      msg`Unable to validate this invite code right now. Check your connection and try again.`,
    )
  )
}

export async function prevalidateInviteCode(
  i18n: I18n,
  inviteCode: string,
  options?: {client?: CampusXrpcClient; serviceUrl?: string},
): Promise<string | null> {
  const emptyError = getEmptyInviteCodeError(i18n, inviteCode)
  if (emptyError) {
    return emptyError
  }
  try {
    const check = await validateInvite(inviteCode.trim(), options)
    if (!check.valid) {
      return formatInviteInvalidReason(i18n, check.reason)
    }
    return null
  } catch (err) {
    return formatInviteError(i18n, err)
  }
}
