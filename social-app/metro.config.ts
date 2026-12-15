// Learn more https://docs.expo.io/guides/customizing-metro
import path from 'node:path'
import {withNanoIcons} from 'react-native-nano-icons/metro'
import {getBundleModeMetroConfig} from 'react-native-worklets/bundleMode/index.js'
import {type CustomResolver} from '@expo/metro/metro-resolver'
import {getDefaultConfig} from '@expo/metro-config'

let config = getDefaultConfig(import.meta.dirname)

if (typeof process.env.RN_SRC_EXT === 'string') {
  // inject `.e2e.ts` and `.e2e.tsx` into the sourceExts when running tests
  config.resolver.sourceExts.unshift(...process.env.RN_SRC_EXT.split(','))
}

config.resolver.assetExts = [...config.resolver.assetExts, 'woff2']

if (config.resolver.resolveRequest) {
  throw Error('Update this override because it is conflicting now.')
}

if (process.env.BSKY_PROFILE) {
  // @ts-expect-error readonly property
  config.cacheVersion += ':PROFILE'
}

const resolver: CustomResolver = (context, moduleName, platform) => {
  if (
    platform === 'web' &&
    /^react-native-gesture-handler(\/|$)/.test(moduleName)
  ) {
    throw new Error(
      `react-native-gesture-handler must not be imported on web (requested from ${context.originModulePath})`,
    )
  }
  /*
   * react-native-webview has no web implementation (its fallback renders
   * "does not support this platform"), so swap in react-native-web-webview
   * to keep external media embeds working. Mirrors the old webpack alias.
   */
  if (platform === 'web' && moduleName === 'react-native-webview') {
    return context.resolveRequest(context, 'react-native-web-webview', platform)
  }
  /*
   * Zod v4 re-exports all 45 human-language error locales via a namespace
   * barrel (`../locales/index.js`) that Metro cannot tree-shake (~288 KB).
   * Keep only the English locale in web bundles.
   */
  if (
    platform === 'web' &&
    context.originModulePath.includes('/node_modules/zod/') &&
    (moduleName === '../locales/index.js' ||
      moduleName === './locales/index.js' ||
      moduleName === './v4/locales/index.js')
  ) {
    return {
      filePath: path.resolve(import.meta.dirname, 'src/lib/zodLocalesShim.ts'),
      type: 'sourceFile',
    }
  }
  if (
    process.env.BSKY_PROFILE &&
    moduleName.endsWith('ReactNativeRenderer-prod')
  ) {
    return context.resolveRequest(
      context,
      moduleName.replace('-prod', '-profiling'),
      platform,
    )
  }
  return context.resolveRequest(context, moduleName, platform)
}

// @ts-expect-error readonly property
config.resolver.resolveRequest = resolver

config.transformer.getTransformOptions = () =>
  Promise.resolve({
    transform: {
      experimentalImportSupport: true,
      inlineRequires: true as false, // ??? typescript why?
    },
  })

config = getBundleModeMetroConfig(config)

/*
 * The icon fonts are baked into the native binary, so a dev client built from
 * an older commit lacks the glyphs the current glyphmaps point at, and those
 * icons render blank. In development this serves the current fonts from the
 * dev server, and nano-icons registers them at runtime when the binary's font
 * doesn't match. When an SVG changes, it also rebuilds that font and its
 * glyphmap in `assets/nano-icons/`, like `pnpm icons:generate` would. It does
 * nothing in production, where the fonts must ship in the binary.
 */
config = withNanoIcons(config)

export default config
