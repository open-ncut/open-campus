import {type I18n} from '@lingui/core'
import {msg} from '@lingui/core/macro'

import {
  getEmptyInviteCodeError,
  MIN_ACCOUNT_PASSWORD_LENGTH,
  prevalidateInviteCode,
} from '#/features/invites/errors'

export type VerifyErrorField = 'none' | 'handle' | 'password' | 'invite'

export function validateMigrationCredentials(
  i18n: I18n,
  {
    newHandle,
    newPassword,
    inviteCode,
    inviteRequired,
  }: {
    newHandle: string
    newPassword: string
    inviteCode: string
    inviteRequired: boolean
  },
): {field: VerifyErrorField; message: string} | null {
  if (!newHandle.trim()) {
    return {
      field: 'handle',
      message: i18n._(msg`Please enter a username`),
    }
  }
  if (newPassword.length < MIN_ACCOUNT_PASSWORD_LENGTH) {
    return {
      field: 'password',
      message: i18n._(msg`Password must be at least 8 characters`),
    }
  }
  if (inviteRequired) {
    const emptyInviteError = getEmptyInviteCodeError(i18n, inviteCode)
    if (emptyInviteError) {
      return {
        field: 'invite',
        message: emptyInviteError,
      }
    }
  }
  return null
}

export function prevalidateMigrationInvite(
  i18n: I18n,
  inviteCode: string,
  serviceUrl: string,
): Promise<string | null> {
  return prevalidateInviteCode(i18n, inviteCode, {serviceUrl})
}
