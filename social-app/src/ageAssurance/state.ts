import {
  AgeAssuranceAccess,
  type AgeAssuranceFlags,
  type AgeAssuranceState,
  AgeAssuranceStatus,
} from '#/ageAssurance/types'

export const FULL_ACCESS_STATE: AgeAssuranceState = {
  lastInitiatedAt: undefined,
  status: AgeAssuranceStatus.Assured,
  access: AgeAssuranceAccess.Full,
}

export const FULL_ACCESS_FLAGS: AgeAssuranceFlags = {
  isAgeRestricted: false,
  adultContentDisabled: false,
  chatDisabled: false,
  groupChatDisabled: false,
  hasDeclaredAge: true,
  isDeclaredUnderAdultAge: false,
  isOverRegionMinAccessAge: true,
  isOverAppMinAccessAge: true,
  allowsDeviceVerification: false,
  hasSharedDeviceSignals: false,
}

export function unsafeGetAndComputeAgeAssurance(_params: {did: string}) {
  return {
    state: FULL_ACCESS_STATE,
    flags: FULL_ACCESS_FLAGS,
  }
}
