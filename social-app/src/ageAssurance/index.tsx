import {type ReactNode} from 'react'

import {FULL_ACCESS_FLAGS, FULL_ACCESS_STATE} from '#/ageAssurance/state'
import {AgeAssuranceAccess, AgeAssuranceStatus} from '#/ageAssurance/types'

export {
  prefetchConfig as prefetchAgeAssuranceConfig,
  prefetchAgeAssuranceServerData,
  refetchServerState as refetchAgeAssuranceServerState,
  usePatchOtherRequiredData as usePatchAgeAssuranceOtherRequiredData,
  usePatchServerState as usePatchAgeAssuranceServerState,
} from '#/ageAssurance/data'
export {logger} from '#/ageAssurance/logger'

const STATIC_CONTEXT = {
  Access: AgeAssuranceAccess,
  Status: AgeAssuranceStatus,
  state: FULL_ACCESS_STATE,
  flags: FULL_ACCESS_FLAGS,
}

export function useAgeAssurance() {
  return STATIC_CONTEXT
}

export function Provider({children}: {children: ReactNode}) {
  return <>{children}</>
}
