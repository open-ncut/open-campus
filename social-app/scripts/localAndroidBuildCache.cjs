/*
 * Local Expo build cache with an ABI-aware partition for Android.
 *
 * `expo run:android` compiles a debug APK for the connected device's ABI only.
 * The stock local provider keys its cache on fingerprint + variant, so an
 * x86_64 emulator APK can be served to an arm64 phone after switching devices.
 * Partition the cache by the connected ABI and skip caching when the target is
 * ambiguous (no adb, or more than one device without ANDROID_SERIAL).
 *
 * The provider is only selected outside CI; EAS and CI keep using the remote
 * cache configured in app.config.js.
 */
const {execFileSync} = require('node:child_process')
const path = require('node:path')

/** @type {{resolveBuildCache: Function, uploadBuildCache: Function}} */
const localProvider = require('expo/local-build-cache-provider').default

const DEVICE_ABIS = new Set(['arm64-v8a', 'armeabi-v7a', 'x86', 'x86_64'])

function adb(args) {
  return execFileSync('adb', args, {
    encoding: 'utf8',
    timeout: 5_000,
    stdio: ['ignore', 'pipe', 'ignore'],
  })
}

function connectedDeviceAbi() {
  try {
    const serial = process.env.ANDROID_SERIAL
    if (serial) {
      const abi = adb([
        '-s',
        serial,
        'shell',
        'getprop',
        'ro.product.cpu.abi',
      ]).trim()
      return DEVICE_ABIS.has(abi) ? abi : null
    }

    const devices = adb(['devices'])
      .split('\n')
      .slice(1)
      .map(line => line.trim().split('\t'))
      .filter(([, state]) => state === 'device')
      .map(([serial]) => serial)

    // Multiple devices mean expo will prompt; the ABI is not known until it
    // does, so bypass the cache instead of risking a wrong-ABI APK.
    if (devices.length !== 1) return null

    const abi = adb([
      '-s',
      devices[0],
      'shell',
      'getprop',
      'ro.product.cpu.abi',
    ]).trim()
    return DEVICE_ABIS.has(abi) ? abi : null
  } catch {
    return null
  }
}

function getOptions(projectRoot, platform) {
  if (platform !== 'android') {
    // Keep the default cache directory for iOS simulator builds.
    return undefined
  }

  const abi = connectedDeviceAbi()
  if (!abi) return null

  return {
    cacheDir: path.join(projectRoot, '.expo', 'build-cache', 'android', abi),
  }
}

module.exports = {
  resolveBuildCache(props) {
    const options = getOptions(props.projectRoot, props.platform)
    if (options === null) return null
    return localProvider.resolveBuildCache(props, options)
  },
  uploadBuildCache(props) {
    const options = getOptions(props.projectRoot, props.platform)
    if (options === null) return null
    return localProvider.uploadBuildCache(props, options)
  },
}
