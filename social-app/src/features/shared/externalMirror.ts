import {type I18n} from '@lingui/core'
import {msg} from '@lingui/core/macro'

import {OPEN_CAMPUS_LABELER_DID} from '#/lib/constants'
import {type com} from '#/lexicons'

export type LegacyPlatform = 'dlxy' | 'xym'
type MirrorPlatform = LegacyPlatform | 'external'

interface ShadowProfileHint {
  platform: LegacyPlatform
  externalUid: string
  shadowDid: string
  displayName: string
}

export const SYNCED_LABEL = 'synced'

const MIRROR_HANDLE_RE = /^(?:u\d+|anon-[^.]+)\.(dlxy|xym)\./i
const SHADOW_UID_HANDLE_RE = /^u(\d+)\.(dlxy|xym)\./i

const LEGACY_PLATFORM_FALLBACK_LABELS: Record<LegacyPlatform, string> = {
  dlxy: 'Dora Campus',
  xym: 'Campus Meow',
}

export function getLegacyPlatformLabel(
  i18n: I18n | undefined,
  platform: LegacyPlatform,
): string {
  if (!i18n) {
    return LEGACY_PLATFORM_FALLBACK_LABELS[platform]
  }
  return platform === 'dlxy'
    ? i18n._(msg`Dora Campus`)
    : i18n._(msg`Campus Meow`)
}

function isCampusLabel(
  label: com.atproto.label.defs.Label,
  val: string,
): boolean {
  return label.val === val && label.src === OPEN_CAMPUS_LABELER_DID
}

function hasMigratedLabel(labels: readonly com.atproto.label.defs.Label[]) {
  return labels.some(
    l => isCampusLabel(l, 'migrated-dlxy') || isCampusLabel(l, 'migrated-xym'),
  )
}

export function getMirrorPlatform(
  profile?: {
    handle?: string
    labels?: com.atproto.label.defs.Label[]
  } | null,
): MirrorPlatform | null {
  if (!profile) {
    return null
  }
  const labels = profile.labels ?? []
  if (hasMigratedLabel(labels)) {
    return null
  }
  if (labels.some(l => isCampusLabel(l, 'mirror-dlxy'))) {
    return 'dlxy'
  }
  if (labels.some(l => isCampusLabel(l, 'mirror-xym'))) {
    return 'xym'
  }
  const match = MIRROR_HANDLE_RE.exec(profile.handle || '')
  if (match) {
    return match[1].toLowerCase() as LegacyPlatform
  }
  if (labels.some(l => isCampusLabel(l, 'anon-mirror'))) {
    return 'external'
  }
  return null
}

export function isExternalMirrorAccount(
  profile?: {
    handle?: string
    labels?: com.atproto.label.defs.Label[]
  } | null,
): boolean {
  return getMirrorPlatform(profile) !== null
}

/**
 * Detect whether a profile view represents an unclaimed `dlxy` or `xym` shadow
 * account so we can offer a direct claim/link/opt-out entry on its profile.
 */
export function extractShadowHintFromProfile(
  profile?: {
    did: string
    handle?: string
    displayName?: string
    labels?: com.atproto.label.defs.Label[]
  } | null,
): ShadowProfileHint | null {
  const mirrorPlatform = getMirrorPlatform(profile)
  if (!profile || (mirrorPlatform !== 'dlxy' && mirrorPlatform !== 'xym')) {
    return null
  }
  const match = SHADOW_UID_HANDLE_RE.exec(profile.handle || '')
  if (!match) {
    return null
  }

  return {
    platform: match[2].toLowerCase() as LegacyPlatform,
    externalUid: match[1],
    shadowDid: profile.did,
    displayName: profile.displayName || profile.handle || '',
  }
}

export function hasSyncedLabel(post: {
  labels?: com.atproto.label.defs.Label[]
}): boolean {
  return Boolean(
    post.labels?.some(label => isCampusLabel(label, SYNCED_LABEL)),
  )
}
