import {type ReactNode} from 'react'

export function Provider({children}: {children: ReactNode}) {
  return <>{children}</>
}

export function RedirectOverlay() {
  return null
}
