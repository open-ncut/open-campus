import {getAge} from '#/lib/strings/time'
import {MIN_ACCESS_AGE} from '#/ageAssurance/const'

export function isUnderAge(birthDate: string, age: number) {
  return getAge(new Date(birthDate)) < age
}

export function useAgeAssuranceRegionConfigWithFallback() {
  return {
    countryCode: '*',
    regionCode: undefined,
    minAccessAge: MIN_ACCESS_AGE,
    rules: [],
  }
}

export const makeAgeRestrictedModerationPrefs = <
  T extends {adultContentEnabled: boolean},
>(
  prefs: T,
): T => ({
  ...prefs,
  adultContentEnabled: false,
})
