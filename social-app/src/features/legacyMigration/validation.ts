import {type I18n} from '@lingui/core'
import {msg} from '@lingui/core/macro'

import {validateInvite} from '#/features/invites/api'
import {
  formatInviteError,
  formatInviteInvalidReason,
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
  if (newPassword.length < 8) {
    return {
      field: 'password',
      message: i18n._(msg`Password must be at least 8 characters`),
    }
  }
  if (inviteRequired && !inviteCode.trim()) {
    return {
      field: 'invite',
      message: i18n._(msg`Please enter your invite code.`),
    }
  }
  return null
}

export async function prevalidateMigrationInvite(
  i18n: I18n,
  inviteCode: string,
  serviceUrl: string,
): Promise<string | null> {
  try {
    const check = await validateInvite(inviteCode.trim(), {serviceUrl})
    if (!check.valid) {
      return formatInviteInvalidReason(i18n, check.reason)
    }
    return null
  } catch (err) {
    return formatInviteError(
      i18n,
      err,
      i18n._(
        msg`Unable to validate this invite code right now. Check your connection and try again.`,
      ),
    )
  }
}
