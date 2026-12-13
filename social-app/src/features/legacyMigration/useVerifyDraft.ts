import {useEffect, useRef} from 'react'
import {useLingui} from '@lingui/react/macro'

import * as Toast from '#/components/Toast'
import {IS_WEB} from '#/env'
import {
  type ChallengeResponse,
  type MigrationAction,
  type ShadowCandidate,
} from './api'

const VERIFY_DRAFT_PREFIX = 'legacy-migration:verify:'

export type VerifyDraft = {
  challenge: ChallengeResponse
  selectedPostId: string
  selectedShadow: ShadowCandidate | null
  action: MigrationAction
  inviteCode?: string
}

function verifyDraftKey(did: string) {
  return `${VERIFY_DRAFT_PREFIX}${did}`
}

export function readVerifyDraft(did?: string): VerifyDraft | null {
  if (!IS_WEB || !did) return null
  try {
    const raw = sessionStorage.getItem(verifyDraftKey(did))
    if (!raw) return null
    const draft = JSON.parse(raw) as VerifyDraft
    if (!draft.challenge?.challengeId || !draft.challenge.expiresAt) {
      sessionStorage.removeItem(verifyDraftKey(did))
      return null
    }
    if (new Date(draft.challenge.expiresAt).getTime() <= Date.now()) {
      sessionStorage.removeItem(verifyDraftKey(did))
      return null
    }
    return draft
  } catch {
    return null
  }
}

export function writeVerifyDraft(
  did: string | undefined,
  draft: VerifyDraft | null,
) {
  if (!IS_WEB || !did) return
  try {
    if (draft) {
      sessionStorage.setItem(verifyDraftKey(did), JSON.stringify(draft))
    } else {
      sessionStorage.removeItem(verifyDraftKey(did))
    }
  } catch {}
}

/**
 * Restores and persists an in-progress verification challenge on web so users
 * switching tabs to comment on the source platform keep their code.
 */
export function useVerifyDraft({
  did,
  activeStep,
  challenge,
  effectivePostId,
  selectedShadow,
  action,
  inviteCode,
  onRestore,
}: {
  did?: string
  activeStep: 'account' | 'action' | 'verify'
  challenge: ChallengeResponse | null
  effectivePostId: string
  selectedShadow: ShadowCandidate | null
  action: MigrationAction
  inviteCode?: string
  onRestore: (draft: VerifyDraft) => void
}) {
  const {t: l} = useLingui()
  const hydratedRef = useRef(false)
  const saveReadyRef = useRef(false)
  const restoredRef = useRef<VerifyDraft | null>(null)

  useEffect(() => {
    if (hydratedRef.current || !did) return
    hydratedRef.current = true
    const draft = readVerifyDraft(did)
    if (!draft) return
    restoredRef.current = draft
    onRestore(draft)
    Toast.show(l`Restored your previous verification code`, {type: 'info'})
  }, [did, l, onRestore])

  useEffect(() => {
    // Skip the initial run so the restore effect can read the saved draft first.
    if (!saveReadyRef.current) {
      saveReadyRef.current = true
      return
    }
    if (!did) return
    if (!challenge || activeStep !== 'verify') {
      writeVerifyDraft(did, null)
      return
    }
    writeVerifyDraft(did, {
      challenge,
      selectedPostId: effectivePostId,
      selectedShadow,
      action,
      inviteCode,
    })
  }, [
    did,
    challenge,
    activeStep,
    effectivePostId,
    selectedShadow,
    action,
    inviteCode,
  ])

  return restoredRef.current !== null
}
