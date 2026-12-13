import {useEffect, useState} from 'react'

import {ErrorBoundary} from '#/view/com/util/ErrorBoundary'
import {
  AppClipOverlay,
  postAppClipMessage,
} from '#/screens/StarterPack/StarterPackLandingScreen'
import {CampusSplashLanding} from '#/components/auth/CampusSplashLanding'

export function SplashScreen({
  onDismiss,
  onPressSignin,
  onPressCreateAccount,
}: {
  onDismiss?: () => void
  onPressSignin: () => void
  onPressCreateAccount: () => void
}) {
  const [showClipOverlay, setShowClipOverlay] = useState(false)

  useEffect(() => {
    if (typeof window === 'undefined') return
    const getParams = new URLSearchParams(window.location.search)
    if (getParams.get('clip') === 'true') {
      setShowClipOverlay(true)
      postAppClipMessage({action: 'present'})
    }
  }, [])

  return (
    <ErrorBoundary>
      <CampusSplashLanding
        onDismiss={onDismiss}
        onPressSignin={onPressSignin}
        onPressCreateAccount={onPressCreateAccount}
      />
      <AppClipOverlay
        visible={showClipOverlay}
        setIsVisible={setShowClipOverlay}
      />
    </ErrorBoundary>
  )
}
