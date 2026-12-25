// Learn more https://docs.expo.io/guides/customizing-metro
import fs from 'node:fs'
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

// @ts-expect-error readonly property
config.cacheVersion = `${config.cacheVersion || ''}:web-opt-v2`

if (process.env.BSKY_PROFILE) {
  // @ts-expect-error readonly property
  config.cacheVersion += ':PROFILE'
}

const sdkLexiconsDir =
  path.resolve(import.meta.dirname, 'node_modules/@bsky/sdk/dist/lexicons') +
  path.sep
const appLexiconsDir =
  path.resolve(import.meta.dirname, 'src/lexicons') + path.sep
const sdkLexiconMapCache = new Map<string, string | null>()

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
   * Reanimated's index re-exports every layout animation/transition and CSS
   * helper, which Metro cannot tree-shake. Route web imports through a small
   * shim that only re-exports the APIs this app actually uses.
   */
  if (platform === 'web' && moduleName === 'react-native-reanimated') {
    return {
      filePath: path.resolve(
        import.meta.dirname,
        'src/lib/reanimatedWebShim.js',
      ),
      type: 'sourceFile',
    }
  }
  if (
    platform === 'web' &&
    moduleName === 'react-native-keyboard-controller'
  ) {
    return {
      filePath: path.resolve(
        import.meta.dirname,
        'src/lib/keyboardControllerShim.web.tsx',
      ),
      type: 'sourceFile',
    }
  }
  /*
   * Zod v4 re-exports all 45 human-language error locales via a namespace
   * barrel (`../locales/index.js`) that Metro cannot tree-shake (~288 KB).
   * Keep only the English locale in web bundles.
   */
  if (platform === 'web' && moduleName === 'react-native-uuid') {
    return {
      filePath: path.resolve(import.meta.dirname, 'src/lib/uuidWebShim.ts'),
      type: 'sourceFile',
    }
  }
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
    platform === 'web' &&
    context.originModulePath.includes('/node_modules/@bsky.app/alf/') &&
    (moduleName === './utils/flatten' ||
      moduleName === './flatten' ||
      moduleName === '../utils/flatten')
  ) {
    return {
      filePath: path.resolve(
        import.meta.dirname,
        'src/lib/alfFlattenWebShim.ts',
      ),
      type: 'sourceFile',
    }
  }
  if (
    platform === 'web' &&
    moduleName.startsWith('.') &&
    context.originModulePath.includes('/node_modules/@bsky/sdk/dist/')
  ) {
    const candidateJs = path.resolve(
      path.dirname(context.originModulePath),
      moduleName,
    )
    if (
      candidateJs.startsWith(sdkLexiconsDir) &&
      candidateJs.endsWith('.js')
    ) {
      let mapped = sdkLexiconMapCache.get(candidateJs)
      if (mapped === undefined) {
        const rel = candidateJs.slice(sdkLexiconsDir.length)
        const localTs = path.join(appLexiconsDir, rel.slice(0, -3) + '.ts')
        mapped = fs.existsSync(localTs) ? localTs : null
        sdkLexiconMapCache.set(candidateJs, mapped)
      }
      if (mapped !== null) {
        return {
          filePath: mapped,
          type: 'sourceFile',
        }
      }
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
