import {type MessageDescriptor} from '@lingui/core'
import {msg} from '@lingui/core/macro'

import {createSanitizedDisplayName} from '#/lib/moderation/create-sanitized-display-name'
import {ArrowBoxLeft_Stroke2_Corner0_Rounded as LeaveIcon} from '#/components/icons/ArrowBoxLeft'
import {ArrowBoxRight_Stroke2_Corner3_Rounded as JoinIcon} from '#/components/icons/ArrowBoxRight'
import {
  ChainLink_Stroke2_Corner0_Rounded as ChainLinkIcon,
  ChainLinkBroken_Stroke2_Corner0_Rounded as ChainLinkBrokenIcon,
} from '#/components/icons/ChainLink'
import {type Props as SVGIconProps} from '#/components/icons/common'
import {
  Lock_Stroke2_Corner0_Rounded as LockIcon,
  Unlock_Stroke2_Corner2_Rounded as UnlockIcon,
} from '#/components/icons/Lock'
import {PencilLine_Stroke2_Corner0_Rounded as PencilIcon} from '#/components/icons/Pencil'
import {type chat} from '#/lexicons'
import {
  systemMessageDataAddMember as chatBskyConvoDefsSystemMessageDataAddMember,
  systemMessageDataCreateJoinLink as chatBskyConvoDefsSystemMessageDataCreateJoinLink,
  systemMessageDataDisableJoinLink as chatBskyConvoDefsSystemMessageDataDisableJoinLink,
  systemMessageDataEditGroup as chatBskyConvoDefsSystemMessageDataEditGroup,
  systemMessageDataEditJoinLink as chatBskyConvoDefsSystemMessageDataEditJoinLink,
  systemMessageDataEnableJoinLink as chatBskyConvoDefsSystemMessageDataEnableJoinLink,
  systemMessageDataLockConvo as chatBskyConvoDefsSystemMessageDataLockConvo,
  systemMessageDataLockConvoPermanently as chatBskyConvoDefsSystemMessageDataLockConvoPermanently,
  systemMessageDataMemberJoin as chatBskyConvoDefsSystemMessageDataMemberJoin,
  systemMessageDataMemberLeave as chatBskyConvoDefsSystemMessageDataMemberLeave,
  systemMessageDataRemoveMember as chatBskyConvoDefsSystemMessageDataRemoveMember,
  systemMessageDataUnlockConvo as chatBskyConvoDefsSystemMessageDataUnlockConvo,
} from '#/lexicons/chat/bsky/convo/defs'
import * as bsky from '#/types/bsky'

export type SystemMessageAction =
  | {
      kind: 'profile'
      profile: chat.bsky.actor.defs.ProfileViewBasic
      displayName: string
    }
  | {kind: 'inviteLink'}

export type SystemMessageInfo = {
  message: MessageDescriptor
  Icon: React.ComponentType<SVGIconProps>
  action?: SystemMessageAction
}

function getProfileAction(
  user: chat.bsky.convo.defs.SystemMessageReferredUser,
  relatedProfiles: Map<string, chat.bsky.actor.defs.ProfileViewBasic>,
): Extract<SystemMessageAction, {kind: 'profile'}> | null {
  const profile = relatedProfiles.get(user.did)
  if (!profile) return null
  return {
    kind: 'profile',
    profile,
    displayName: createSanitizedDisplayName(profile),
  }
}

export function getSystemMessageInfo(
  data: chat.bsky.convo.defs.SystemMessageView['data'],
  relatedProfiles: Map<string, chat.bsky.actor.defs.ProfileViewBasic>,
  opts = {short: false},
): SystemMessageInfo | null {
  if (bsky.isType(chatBskyConvoDefsSystemMessageDataAddMember, data)) {
    const action = getProfileAction(data.member, relatedProfiles)
    return {
      Icon: JoinIcon,
      message: action
        ? opts.short
          ? msg`${action.displayName} was added`
          : msg`${action.displayName} was added to the group`
        : opts.short
          ? msg`Someone was added`
          : msg`Someone was added to the group`,
      action: action ?? undefined,
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataRemoveMember, data)
  ) {
    const action = getProfileAction(data.member, relatedProfiles)
    return {
      Icon: LeaveIcon,
      message: action
        ? opts.short
          ? msg`${action.displayName} was removed`
          : msg`${action.displayName} was removed from the group`
        : opts.short
          ? msg`Someone was removed`
          : msg`Someone was removed from the group`,
      action: action ?? undefined,
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataMemberJoin, data)
  ) {
    const action = getProfileAction(data.member, relatedProfiles)
    return {
      Icon: JoinIcon,
      message: action
        ? opts.short
          ? msg`${action.displayName} joined`
          : msg`${action.displayName} joined the group`
        : opts.short
          ? msg`Someone joined`
          : msg`Someone joined the group`,
      action: action ?? undefined,
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataMemberLeave, data)
  ) {
    const action = getProfileAction(data.member, relatedProfiles)
    return {
      Icon: LeaveIcon,
      message: action
        ? opts.short
          ? msg`${action.displayName} left`
          : msg`${action.displayName} left the group`
        : opts.short
          ? msg`Someone left`
          : msg`Someone left the group`,
      action: action ?? undefined,
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataLockConvo, data)
  ) {
    return {Icon: LockIcon, message: msg`Chat locked`}
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataUnlockConvo, data)
  ) {
    return {Icon: UnlockIcon, message: msg`Chat unlocked`}
  } else if (
    bsky.isType(
      chatBskyConvoDefsSystemMessageDataLockConvoPermanently,
      data,
    )
  ) {
    return {Icon: LockIcon, message: msg`Chat ended`}
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataEditGroup, data)
  ) {
    return {
      Icon: PencilIcon,
      message:
        data.newName && !opts.short
          ? msg`Chat title changed to ${data.newName}`
          : msg`Chat title changed`,
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataCreateJoinLink, data)
  ) {
    return {
      Icon: ChainLinkIcon,
      message: msg`Invite link created`,
      action: {kind: 'inviteLink'},
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataEditJoinLink, data)
  ) {
    return {
      Icon: ChainLinkIcon,
      message: msg`Invite link edited`,
      action: {kind: 'inviteLink'},
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataEnableJoinLink, data)
  ) {
    return {
      Icon: ChainLinkIcon,
      message: msg`Invite link enabled`,
      action: {kind: 'inviteLink'},
    }
  } else if (
    bsky.isType(chatBskyConvoDefsSystemMessageDataDisableJoinLink, data)
  ) {
    return {
      Icon: ChainLinkBrokenIcon,
      message: msg`Invite link disabled`,
      action: {kind: 'inviteLink'},
    }
  }
  return null
}
