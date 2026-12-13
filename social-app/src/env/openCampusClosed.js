// @ts-check

/**
 * @param {{
 *   envValue?: string
 *   isReleaseBuild?: boolean
 *   strict?: boolean
 * }} [options]
 * @returns {boolean}
 */
function resolveOpenCampusClosed({
  envValue,
  isReleaseBuild = false,
  strict = false,
} = {}) {
  const enabled = envValue !== 'false' && envValue !== '0'
  if (!enabled && isReleaseBuild) {
    if (strict) {
      throw new Error(
        'EXPO_PUBLIC_OPEN_CAMPUS_CLOSED cannot be disabled in release/production builds',
      )
    }
    return true
  }
  return enabled
}

module.exports = {
  resolveOpenCampusClosed,
}
