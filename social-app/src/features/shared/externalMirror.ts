import {type com} from '#/lexicons'

export type LegacyPlatform = 'dlxy' | 'xym'
export type MirrorPlatform = LegacyPlatform | 'external'

export interface ShadowProfileHint {
  platform: LegacyPlatform
  externalUid: string
  shadowDid: string
  displayName: string
}

export const SYNCED_LABEL = 'synced'

const MIRROR_HANDLE_RE = /^(?:u\d+|anon-[^.]+)\.(dlxy|xym)\./i
const SHADOW_UID_HANDLE_RE = /^u(\d+)\.(dlxy|xym)\./i

function hasMigratedLabel(labels: readonly com.atproto.label.defs.Label[]) {
  return labels.some(l => l.val === 'migrated-dlxy' || l.val === 'migrated-xym')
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
  if (labels.some(l => l.val === 'mirror-dlxy')) {
    return 'dlxy'
  }
  if (labels.some(l => l.val === 'mirror-xym')) {
    return 'xym'
  }
  const match = MIRROR_HANDLE_RE.exec(profile.handle || '')
  if (match) {
    return match[1].toLowerCase() as LegacyPlatform
  }
  if (labels.some(l => l.val === 'anon-mirror')) {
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
  if (!profile) {
    return null
  }
  const labels = profile.labels ?? []
  if (hasMigratedLabel(labels)) {
    return null
  }
  const hasMirrorDlxy = labels.some(l => l.val === 'mirror-dlxy')
  const hasMirrorXym = labels.some(l => l.val === 'mirror-xym')
  const match = SHADOW_UID_HANDLE_RE.exec(profile.handle || '')
  if (!match && !hasMirrorDlxy && !hasMirrorXym) {
    return null
  }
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
  return Boolean(post.labels?.some(label => label.val === SYNCED_LABEL))
}

export function getPostSourcePlatform(post: {
  labels?: com.atproto.label.defs.Label[]
  author: {
    handle?: string
    labels?: com.atproto.label.defs.Label[]
  }
}): LegacyPlatform | null {
  const postLabels = post.labels ?? []
  if (postLabels.some(label => label.val === 'synced-dlxy')) {
    return 'dlxy'
  }
  if (postLabels.some(label => label.val === 'synced-xym')) {
    return 'xym'
  }

  if (hasMigratedLabel(post.author.labels ?? [])) {
    return null
  }

  const mirror = getMirrorPlatform(post.author)
  return mirror === 'dlxy' || mirror === 'xym' ? mirror : null
}
