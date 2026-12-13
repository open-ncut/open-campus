import {useEffect, useRef, useState} from 'react'
import {useLingui} from '@lingui/react/macro'
import {useQueryClient} from '@tanstack/react-query'

import {OPEN_CAMPUS_SERVICE} from '#/lib/constants'
import {useHaptics} from '#/lib/haptics'
import {cleanError} from '#/lib/strings/errors'
import {useServiceQuery} from '#/state/queries/service'
import {useSession, useSessionApi} from '#/state/session'
import * as Toast from '#/components/Toast'
import {formatInviteError} from '#/features/invites/errors'
import {
  clearPendingInviteCode,
  peekPendingInviteCode,
} from '#/features/invites/pending-invite'
import {
  type ChallengeResponse,
  formatSuggestedPostLabel,
  isVerificationPendingError,
  type LegacyPlatform,
  type MigrationAction,
  type ShadowCandidate,
  type VerifyAndApplyResult,
} from './api'
import {type PlatformFilter} from './components/AccountSelectStep'
import {
  LEGACY_SHADOWS_RQKEY_ROOT,
  useCreateMigrationChallengeMutation,
  useLegacyShadowsQuery,
  useVerifyAndApplyMigrationMutation,
} from './queries'
import {useVerifyDraft} from './useVerifyDraft'
import {
  prevalidateMigrationInvite,
  validateMigrationCredentials,
  type VerifyErrorField,
} from './validation'

export type MigrationStep = 'account' | 'action' | 'verify'

export const STEP_INDEX: Record<MigrationStep, number> = {
  account: 0,
  action: 1,
  verify: 2,
}

/**
 * campus-sync confirms the challenge comment asynchronously. Retry within this
 * window before surfacing "not synced yet" as a failure.
 */
const VERIFICATION_POLL_TIMEOUT_MS = 30_000
const VERIFICATION_POLL_INTERVAL_MS = 2_000

function sleep(ms: number) {
  return new Promise<void>(resolve => {
    setTimeout(resolve, ms)
  })
}

export function useMigrationFlow({
  initialPlatform,
  initialUid,
  initialDisplayName,
  onNavigateProfile,
}: {
  initialPlatform?: LegacyPlatform
  initialUid?: string
  initialDisplayName?: string
  onNavigateProfile: (handle: string) => void
}) {
  const {t: l, i18n} = useLingui()
  const haptics = useHaptics()
  const queryClient = useQueryClient()
  const {currentAccount, hasSession} = useSession()
  const {login} = useSessionApi()
  const serviceUrl = currentAccount?.service || OPEN_CAMPUS_SERVICE
  const serviceQuery = useServiceQuery(serviceUrl)
  const inviteCodeRequired = Boolean(serviceQuery.data?.inviteCodeRequired)

  const [platformFilter, setPlatformFilter] = useState<PlatformFilter>(
    initialPlatform ?? 'all',
  )
  const [query, setQuery] = useState(initialUid || initialDisplayName || '')
  const [debouncedQuery, setDebouncedQuery] = useState(
    initialUid || initialDisplayName || '',
  )

  useEffect(() => {
    const timer = setTimeout(() => {
      setDebouncedQuery(query)
    }, 200)
    return () => clearTimeout(timer)
  }, [query])

  const shadowsQuery = useLegacyShadowsQuery({
    q: debouncedQuery,
    platform: platformFilter,
  })
  const createChallengeMutation = useCreateMigrationChallengeMutation()
  const verifyMutation = useVerifyAndApplyMigrationMutation()

  const handledInitialRouteRef = useRef(false)
  const [activeStep, setActiveStep] = useState<MigrationStep>('account')
  const [selectedShadow, setSelectedShadow] = useState<ShadowCandidate | null>(
    null,
  )
  const [action, setAction] = useState<MigrationAction>(
    hasSession ? 'claim_merge' : 'claim_upgrade',
  )
  const [challenge, setChallenge] = useState<ChallengeResponse | null>(null)
  const [selectedPostId, setSelectedPostId] = useState('')
  const [newHandle, setNewHandle] = useState('')
  const [newPassword, setNewPassword] = useState('')
  const [newEmail, setNewEmail] = useState('')
  const [newDisplayName, setNewDisplayName] = useState('')
  const [inviteCode, setInviteCode] = useState(
    () => peekPendingInviteCode() ?? '',
  )
  const [verifying, setVerifying] = useState(false)
  const [waitingForSync, setWaitingForSync] = useState(false)
  const [verifyError, setVerifyError] = useState<string | null>(null)
  const [errorField, setErrorField] = useState<VerifyErrorField>('none')

  const shadows = shadowsQuery.data ?? []

  // Auto-select candidate when opened from a shadow profile entry point.
  useEffect(() => {
    if (
      !initialUid ||
      handledInitialRouteRef.current ||
      !shadowsQuery.isSuccess
    ) {
      return
    }
    handledInitialRouteRef.current = true
    const exact = shadows.find(
      s =>
        s.externalUid === initialUid &&
        (platformFilter === 'all' || s.platform === platformFilter),
    )
    if (exact) {
      setSelectedShadow(exact)
      setSelectedPostId(exact.samplePosts?.[0]?.postId ?? '')
      setActiveStep('action')
    }
  }, [initialUid, platformFilter, shadows, shadowsQuery.isSuccess])

  const selectablePosts =
    challenge?.suggestedPosts && challenge.suggestedPosts.length > 0
      ? challenge.suggestedPosts
      : (selectedShadow?.samplePosts ?? [])

  const postOptions = selectablePosts.map(post => ({
    value: post.postId,
    label: formatSuggestedPostLabel(i18n, post),
  }))

  const effectivePostId = postOptions.some(o => o.value === selectedPostId)
    ? selectedPostId
    : (postOptions[0]?.value ?? '')

  const hasRestoredDraft = useVerifyDraft({
    did: currentAccount?.did,
    activeStep,
    challenge,
    effectivePostId,
    selectedShadow,
    action,
    inviteCode,
    onRestore: draft => {
      setChallenge(draft.challenge)
      setSelectedShadow(draft.selectedShadow)
      setSelectedPostId(draft.selectedPostId)
      setAction(draft.action)
      if (draft.inviteCode) {
        setInviteCode(draft.inviteCode)
      }
      setActiveStep('verify')
    },
  })

  useEffect(() => {
    if (hasRestoredDraft) return
    setAction(hasSession ? 'claim_merge' : 'claim_upgrade')
  }, [hasRestoredDraft, hasSession])

  const clearVerifyStepState = (shadow?: ShadowCandidate | null) => {
    setChallenge(null)
    setSelectedPostId(shadow?.samplePosts?.[0]?.postId ?? '')
    setNewHandle('')
    setNewPassword('')
    setNewEmail('')
    setNewDisplayName('')
    setVerifyError(null)
    setWaitingForSync(false)
    setErrorField('none')
  }

  const handleStepRollback = (next: string) => {
    if (next !== 'account' && next !== 'action' && next !== 'verify') return
    if (STEP_INDEX[next] >= STEP_INDEX[activeStep]) return
    if (next === 'account') {
      setAction(hasSession ? 'claim_merge' : 'claim_upgrade')
      clearVerifyStepState(selectedShadow)
      setActiveStep('account')
    } else if (next === 'action') {
      clearVerifyStepState(selectedShadow)
      setActiveStep('action')
    }
  }

  const handleSelectShadow = (item: ShadowCandidate) => {
    const isSame =
      selectedShadow?.platform === item.platform &&
      selectedShadow?.externalUid === item.externalUid
    setSelectedShadow(item)
    if (!isSame) {
      setAction(hasSession ? 'claim_merge' : 'claim_upgrade')
      clearVerifyStepState(item)
    }
  }

  const handleSelectAction = (next: MigrationAction) => {
    setAction(next)
    clearVerifyStepState(selectedShadow)
  }

  const handleCreateChallenge = async () => {
    if (!selectedShadow) return
    setVerifyError(null)
    setErrorField('none')
    try {
      const ch = await createChallengeMutation.mutateAsync({
        platform: selectedShadow.platform,
        externalUid: selectedShadow.externalUid,
        action,
        targetPostId: effectivePostId || undefined,
      })
      setChallenge(ch)
      const nextPosts = ch.suggestedPosts ?? selectedShadow.samplePosts ?? []
      if (
        !nextPosts.some(p => p.postId === selectedPostId) &&
        nextPosts.length > 0
      ) {
        setSelectedPostId(nextPosts[0].postId)
      }
      setActiveStep('verify')
      haptics.success()
      Toast.show(l`Verification code generated`, {type: 'success'})
    } catch (err) {
      haptics.error()
      Toast.show(cleanError(err) || l`Could not generate verification code`, {
        type: 'error',
      })
    }
  }

  const resetCompletedFlow = () => {
    clearVerifyStepState(null)
    setAction(hasSession ? 'claim_merge' : 'claim_upgrade')
    setSelectedShadow(null)
    setActiveStep('account')
  }

  const handleVerifyAndApply = async () => {
    if (!challenge) return
    if (!effectivePostId) {
      setVerifyError(l`Please select a post for verification`)
      return
    }
    const needsCredentials =
      challenge.action === 'claim_upgrade' ||
      challenge.action === 'claim_separate'
    if (needsCredentials) {
      const validationErr = validateMigrationCredentials(i18n, {
        newHandle,
        newPassword,
        inviteCode,
        inviteRequired: inviteCodeRequired,
      })
      if (validationErr) {
        setErrorField(validationErr.field)
        setVerifyError(validationErr.message)
        return
      }
    }

    setVerifying(true)
    setVerifyError(null)
    setWaitingForSync(false)
    setErrorField('none')
    try {
      if (needsCredentials && inviteCodeRequired) {
        const inviteErr = await prevalidateMigrationInvite(
          i18n,
          inviteCode,
          serviceUrl,
        )
        if (inviteErr) {
          setErrorField('invite')
          setVerifyError(inviteErr)
          return
        }
      }

      const startedAt = Date.now()
      let res: VerifyAndApplyResult
      for (;;) {
        try {
          res = await verifyMutation.mutateAsync({
            challengeId: challenge.challengeId,
            postId: effectivePostId,
            handle: needsCredentials ? newHandle.trim() : undefined,
            password: needsCredentials ? newPassword : undefined,
            email:
              needsCredentials && newEmail.trim() ? newEmail.trim() : undefined,
            displayName:
              needsCredentials && newDisplayName.trim()
                ? newDisplayName.trim()
                : undefined,
            inviteCode:
              needsCredentials && inviteCodeRequired
                ? inviteCode.trim()
                : undefined,
          })
          break
        } catch (err) {
          if (!isVerificationPendingError(err)) throw err
          const elapsed = Date.now() - startedAt
          if (elapsed >= VERIFICATION_POLL_TIMEOUT_MS) throw err
          setWaitingForSync(true)
          await sleep(
            Math.min(
              VERIFICATION_POLL_INTERVAL_MS,
              VERIFICATION_POLL_TIMEOUT_MS - elapsed,
            ),
          )
        }
      }
      setWaitingForSync(false)
      haptics.success()

      if (res.action === 'claim_merge') {
        const moved = res.postsMoved ?? 0
        Toast.show(l`Merged ${moved} posts into your current account`, {
          type: 'success',
        })
        resetCompletedFlow()
        await queryClient.invalidateQueries()
      } else if (
        res.action === 'claim_upgrade' ||
        res.action === 'claim_separate'
      ) {
        clearPendingInviteCode()
        const claimedHandle = res.handle || newHandle.trim()
        try {
          await login(
            {
              service: serviceUrl,
              identifier: claimedHandle,
              password: newPassword,
            },
            'LoginForm',
          )
          Toast.show(
            res.action === 'claim_upgrade'
              ? l`Account claimed`
              : l`Separate account created`,
            {type: 'success'},
          )
          onNavigateProfile(claimedHandle)
          return
        } catch {
          Toast.show(l`Account claimed. Sign in with @${claimedHandle}.`, {
            type: 'success',
          })
        }
        setInviteCode('')
        resetCompletedFlow()
      } else if (res.action === 'opt_out') {
        const removed = res.removedPosts ?? 0
        Toast.show(l`Removed ${removed} posts and stopped syncing`, {
          type: 'success',
        })
        resetCompletedFlow()
        await queryClient.invalidateQueries({
          queryKey: [LEGACY_SHADOWS_RQKEY_ROOT],
        })
      }
    } catch (err) {
      haptics.error()
      setVerifyError(
        formatInviteError(
          i18n,
          err,
          cleanError(err) || l`Verification failed. Please try again.`,
        ),
      )
    } finally {
      setWaitingForSync(false)
      setVerifying(false)
    }
  }

  return {
    platformFilter,
    setPlatformFilter,
    query,
    setQuery,
    submitSearch: () => setDebouncedQuery(query),
    shadowsQuery,
    shadows,
    activeStep,
    setActiveStep,
    selectedShadow,
    action,
    challenge,
    postOptions,
    effectivePostId,
    creatingChallenge: createChallengeMutation.isPending,
    verifying,
    waitingForSync,
    verifyError,
    errorField,
    newHandle,
    newPassword,
    newDisplayName,
    newEmail,
    inviteCode,
    inviteCodeRequired,
    setSelectedPostId,
    setNewHandle,
    setNewPassword,
    setNewDisplayName,
    setNewEmail,
    setInviteCode,
    clearVerifyError: () => setVerifyError(null),
    clearErrorFieldIfMatching: (field: 'handle' | 'password' | 'invite') => {
      if (errorField === field) setErrorField('none')
    },
    handleStepRollback,
    handleSelectShadow,
    handleSelectAction,
    handleCreateChallenge,
    handleVerifyAndApply,
  }
}
