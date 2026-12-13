import {useEffect, useState} from 'react'

import {useSession} from '#/state/session'
import {useLoggedOutView} from '#/state/shell/logged-out'
import {IS_WEB, OPEN_CAMPUS_CLOSED} from '#/env'
import {type WelcomeModalControl} from './useWelcomeModal.shared'

export function useWelcomeModal(): WelcomeModalControl {
  const {hasSession} = useSession()
  const {showLoggedOut} = useLoggedOutView()
  const [isOpen, setIsOpen] = useState(false)

  const open = () => setIsOpen(true)
  const close = () => setIsOpen(false)

  useEffect(() => {
    if (
      !IS_WEB ||
      OPEN_CAMPUS_CLOSED ||
      hasSession ||
      showLoggedOut ||
      typeof window === 'undefined' ||
      window.location.pathname !== '/' ||
      localStorage.getItem('welcomeModalShown') === 'true'
    ) {
      return
    }
    const timer = setTimeout(() => {
      localStorage.setItem('welcomeModalShown', 'true')
      setIsOpen(true)
    }, 1000)
    return () => clearTimeout(timer)
  }, [hasSession, showLoggedOut])

  return {
    isOpen: !OPEN_CAMPUS_CLOSED && isOpen && !hasSession && !showLoggedOut,
    open,
    close,
  }
}
