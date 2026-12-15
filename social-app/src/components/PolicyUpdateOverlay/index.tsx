import {type ReactNode} from 'react'

const COMPLETED_POLICY_UPDATE_CONTEXT = {
  state: {
    completed: true,
    complete() {},
  },
}

export function Provider({children}: {children: ReactNode}) {
  return <>{children}</>
}

export function Outlet() {
  return null
}

export function PolicyUpdateOverlay() {
  return null
}

export function usePolicyUpdateContext() {
  return COMPLETED_POLICY_UPDATE_CONTEXT
}
