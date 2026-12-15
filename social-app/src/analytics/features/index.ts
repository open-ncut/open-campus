import {type I18n} from '@lingui/core'

import {Features} from '#/analytics/features/types'
import {type Metadata} from '#/analytics/metadata'

export {Features} from '#/analytics/features/types'

export type FeatureFetchStrategy = 'prefer-low-latency' | 'prefer-fresh-gates'

function isEnabledInClosedMode(feature: Features): boolean {
  return feature === Features.WebListVirtualizationEnable
}

/**
 * Open Campus runs in closed mode with GrowthBook disabled.
 * Keep a tiny zero-dependency shim so callers and types stay intact without
 * bundling `@growthbook/growthbook`.
 */
export const features = {
  isOn(feature: Features): boolean {
    return isEnabledInClosedMode(feature)
  },
  getFeatureValue<T>(_feature: Features, defaultValue: T): T {
    return defaultValue
  },
  getFeatures(): Record<string, unknown> {
    return {}
  },
  getAttributes(): Record<string, unknown> {
    return {}
  },
  setAttributes(_attrs: Record<string, unknown>) {},
  setForcedFeatures(_map: Map<string, unknown>) {},
  getForcedFeatures(): Map<string, unknown> {
    return new Map()
  },
  evalFeature(feature: Features) {
    const enabled = isEnabledInClosedMode(feature)
    return {
      value: (enabled ? true : null) as unknown,
      on: enabled,
      off: !enabled,
      source: enabled ? ('defaultValue' as const) : ('unknownFeature' as const),
    }
  },
  setTrackingCallback(_cb: unknown) {},
  setFeatureUsageCallback(_cb: unknown) {},
}

export const init: Promise<void> = Promise.resolve()

export async function refresh(_opts?: {strategy: FeatureFetchStrategy}) {}

export function getFeatures() {
  return features.getFeatures()
}

export function getFeatureDescription(
  _feature: Features,
  _i18n: I18n,
): {key: Features; name: string; description: string} | undefined {
  return undefined
}

export function getTargetedFeatures(): Features[] {
  return []
}

export function setAttributes(_metadata: Metadata) {}
