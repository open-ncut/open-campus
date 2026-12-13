import {type I18n} from '@lingui/core'
import {msg} from '@lingui/core/macro'

import {type CampusXrpcClient, campusXrpcFetch} from '#/lib/campus-xrpc'
import {formatDateTime} from '#/lib/strings/time'
import {
  extractShadowHintFromProfile,
  type LegacyPlatform,
  type ShadowProfileHint,
} from '#/features/shared/externalMirror'

export {
  extractShadowHintFromProfile,
  type LegacyPlatform,
  type ShadowProfileHint,
}

export type MigrationAction =
  'claim_upgrade' | 'claim_merge' | 'claim_separate' | 'opt_out'

export type SyncMode = 'mirror_to_owner' | 'paused' | 'opt_out'

export interface SuggestedPost {
  postId: string
  preview: string
  authorName: string
  createdAt: string
  isOwnPost: boolean
}

export interface ShadowCandidate {
  platform: LegacyPlatform
  externalUid: string
  shadowDid: string
  handle: string
  displayName: string
  avatar?: string
  postsCount: number
  followersCount: number
  samplePostIds: string[]
  samplePosts?: SuggestedPost[]
}

export interface LegacyBinding {
  platform: LegacyPlatform
  externalUid: string
  shadowDid: string
  claimStatus: string
  syncMode: SyncMode
  showHeritageBadge: boolean
  lastExternalNickname?: string | null
  avatar?: string | null
  claimedAt?: string | null
}

export interface ChallengeResponse {
  challengeId: string
  challengeCode: string
  platform: LegacyPlatform
  externalUid: string
  action: MigrationAction
  suggestedPostIds: string[]
  suggestedPosts?: SuggestedPost[]
  expiresAt: string
  instructions: string
}

export interface VerifyAndApplyResult {
  ok: boolean
  action: MigrationAction
  did?: string
  handle?: string
  primaryDid?: string
  mergedShadowDid?: string
  postsMoved?: number
  removedPosts?: number
  inherited?: {
    postsCount: number
    followersCount: number
    unreadNotifications: number
  }
  totals?: {
    postsCount: number
    followersCount: number
    unreadNotifications: number
  }
}

export function platformLabel(i18n: I18n, platform: LegacyPlatform): string {
  return platform === 'dlxy'
    ? i18n._(msg`Dora Campus`)
    : i18n._(msg`Campus Meow`)
}

export function syncModeLabel(i18n: I18n, mode: SyncMode): string {
  switch (mode) {
    case 'mirror_to_owner':
      return i18n._(msg`Syncing`)
    case 'paused':
      return i18n._(msg`Paused`)
    case 'opt_out':
      return i18n._(msg`Disabled`)
  }
}

export function actionLabel(i18n: I18n, action: MigrationAction): string {
  switch (action) {
    case 'claim_merge':
      return i18n._(msg`Merge into current account`)
    case 'claim_separate':
      return i18n._(msg`Create separate account`)
    case 'claim_upgrade':
      return i18n._(msg`Claim and sign in`)
    case 'opt_out':
      return i18n._(msg`Remove synced content`)
  }
}

export function formatSuggestedPostLabel(
  i18n: I18n,
  post: SuggestedPost,
): string {
  const parts = [post.preview]
  if (!post.isOwnPost && post.authorName) {
    parts.push(post.authorName)
  }
  if (post.createdAt && !Number.isNaN(Date.parse(post.createdAt))) {
    parts.push(
      formatDateTime(i18n, post.createdAt, {
        month: 'numeric',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
      }),
    )
  }
  return parts.join(' · ')
}

/**
 * campus-sync records the challenge comment asynchronously, so a verification
 * attempt can legitimately arrive before the proof does. Callers should poll
 * again instead of surfacing this as a failure.
 */
export function isVerificationPendingError(error: unknown): boolean {
  return (
    typeof error === 'object' &&
    error !== null &&
    (error as {code?: unknown}).code === 'VerificationPending'
  )
}

export async function searchShadows(
  params: {q?: string; platform?: LegacyPlatform; limit?: number} = {},
  options?: {serviceUrl?: string; signal?: AbortSignal},
): Promise<ShadowCandidate[]> {
  const trimmed = params.q?.trim()
  const data = await campusXrpcFetch<{shadows?: ShadowCandidate[]}>({
    path: '/xrpc/org.openncut.migration.searchShadow',
    params: {
      q: trimmed || undefined,
      platform: params.platform,
      limit: params.limit,
    },
    serviceUrl: options?.serviceUrl,
    requireAuth: false,
    signal: options?.signal,
  })
  return data.shadows ?? []
}

export async function createMigrationChallenge(
  client: CampusXrpcClient,
  input: {
    platform: LegacyPlatform
    externalUid: string
    action: MigrationAction
    targetPostId?: string
  },
  serviceUrl?: string,
): Promise<ChallengeResponse> {
  return campusXrpcFetch<ChallengeResponse>({
    path: '/xrpc/org.openncut.migration.createChallenge',
    method: 'POST',
    body: input,
    client,
    serviceUrl,
    requireAuth: false,
  })
}

export async function verifyAndApplyMigration(
  client: CampusXrpcClient,
  input: {
    challengeId: string
    postId: string
    handle?: string
    password?: string
    email?: string
    displayName?: string
    inviteCode?: string
  },
  serviceUrl?: string,
): Promise<VerifyAndApplyResult> {
  return campusXrpcFetch<VerifyAndApplyResult>({
    path: '/xrpc/org.openncut.migration.verifyAndApply',
    method: 'POST',
    body: input,
    client,
    serviceUrl,
    requireAuth: false,
  })
}

export async function listLegacyBindings(
  client: CampusXrpcClient,
): Promise<LegacyBinding[]> {
  const data = await campusXrpcFetch<{bindings?: LegacyBinding[]}>({
    path: '/xrpc/org.openncut.migration.listBindings',
    client,
  })
  return data.bindings ?? []
}

export async function updateLegacySyncMode(
  client: CampusXrpcClient,
  input: {
    platform: LegacyPlatform
    externalUid: string
    syncMode?: SyncMode
    showHeritageBadge?: boolean
  },
): Promise<{ok: boolean}> {
  return campusXrpcFetch<{ok: boolean}>({
    path: '/xrpc/org.openncut.migration.updateSyncMode',
    method: 'POST',
    body: input,
    client,
  })
}
