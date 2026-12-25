import {platform} from '#/alf'

export const PROP_1 = {
  light: platform({
    native: require('../../../../assets/images/onboarding/value_prop_1_light.avif'),
    web: require('../../../../assets/images/onboarding/value_prop_1_light_borderless.avif'),
  }),
  dim: platform({
    native: require('../../../../assets/images/onboarding/value_prop_1_dim.avif'),
    web: require('../../../../assets/images/onboarding/value_prop_1_dim_borderless.avif'),
  }),
  dark: platform({
    native: require('../../../../assets/images/onboarding/value_prop_1_dark.avif'),
    web: require('../../../../assets/images/onboarding/value_prop_1_dark_borderless.avif'),
  }),
} as const

export const PROP_2 = {
  light: require('../../../../assets/images/onboarding/value_prop_2_light.avif'),
  dim: require('../../../../assets/images/onboarding/value_prop_2_dim.avif'),
  dark: require('../../../../assets/images/onboarding/value_prop_2_dark.avif'),
} as const

export const PROP_3 = {
  light: require('../../../../assets/images/onboarding/value_prop_3_light.avif'),
  dim: require('../../../../assets/images/onboarding/value_prop_3_dim.avif'),
  dark: require('../../../../assets/images/onboarding/value_prop_3_dark.avif'),
} as const
