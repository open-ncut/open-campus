import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'

import {usePrefetchJoinLinkPreviews} from '#/state/queries/usePrefetchJoinLinkPreviews'
import {useSession} from '#/state/session'
import {
  useActiveGroupChatJoinRequest,
  useSetActiveLanding,
} from '#/state/shell/landing'
import {useDialogControl} from '#/components/Dialog/context'
import {createLazyDialog} from '#/components/Dialog/LazyDialog'
import {type DialogControlProps} from '#/components/Dialog/types'

function useVerifyEmailDialogControl() {
  return useIntentDialogs().verifyEmailDialogControl
}

function useGroupChatJoinDialogControl() {
  return useIntentDialogs().groupChatJoinDialogControl
}

const LazyVerifyEmailIntentDialog = createLazyDialog(
  () =>
    import('#/components/intents/VerifyEmailIntentDialog').then(
      m => m.VerifyEmailIntentDialog,
    ),
  useVerifyEmailDialogControl,
)
const LazyGroupChatJoinDialog = createLazyDialog(
  () =>
    import('#/components/intents/GroupChatJoinDialog').then(
      m => m.GroupChatJoinDialog,
    ),
  useGroupChatJoinDialogControl,
)

interface Context {
  verifyEmailDialogControl: DialogControlProps
  verifyEmailState: {code: string} | undefined
  setVerifyEmailState: (state: {code: string} | undefined) => void
  groupChatJoinDialogControl: DialogControlProps
  groupChatJoinState: {code: string} | undefined
  setGroupChatJoinState: (state: {code: string} | undefined) => void
}

const Context = createContext({} as Context)
Context.displayName = 'IntentDialogsContext'
export const useIntentDialogs = () => useContext(Context)

export function Provider({children}: {children: React.ReactNode}) {
  const verifyEmailDialogControl = useDialogControl()
  const [verifyEmailState, setVerifyEmailState] = useState<
    {code: string} | undefined
  >()
  const groupChatJoinDialogControl = useDialogControl()
  const [groupChatJoinState, setGroupChatJoinState] = useState<
    {code: string} | undefined
  >()

  const {hasSession} = useSession()
  const groupChatLanding = useActiveGroupChatJoinRequest()
  const setActiveLanding = useSetActiveLanding()
  const prefetchJoinLinkPreviews = usePrefetchJoinLinkPreviews()
  const landingHandledRef = useRef(false)

  useEffect(() => {
    if (hasSession && groupChatLanding && !landingHandledRef.current) {
      landingHandledRef.current = true
      const code = groupChatLanding.code
      setActiveLanding(undefined)
      const prefetch = prefetchJoinLinkPreviews({
        codes: [code],
        hasSession: true,
      })
      void Promise.race([
        prefetch,
        new Promise(res => setTimeout(res, 200)),
      ]).finally(() => {
        setGroupChatJoinState({code})
        groupChatJoinDialogControl.open()
      })
    }
    if (!groupChatLanding) {
      landingHandledRef.current = false
    }
  }, [
    hasSession,
    groupChatLanding,
    setActiveLanding,
    setGroupChatJoinState,
    prefetchJoinLinkPreviews,
    groupChatJoinDialogControl,
  ])

  const value = useMemo(
    () => ({
      verifyEmailDialogControl,
      verifyEmailState,
      setVerifyEmailState,
      groupChatJoinDialogControl,
      groupChatJoinState,
      setGroupChatJoinState,
    }),
    [
      verifyEmailDialogControl,
      verifyEmailState,
      setVerifyEmailState,
      groupChatJoinDialogControl,
      groupChatJoinState,
      setGroupChatJoinState,
    ],
  )

  return (
    <Context.Provider value={value}>
      {children}
      <LazyVerifyEmailIntentDialog />
      <LazyGroupChatJoinDialog />
    </Context.Provider>
  )
}
