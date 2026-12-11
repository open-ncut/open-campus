import {type FontVariant, type TextStyle} from 'react-native'
import {decode as decodeBase85} from 'base85'
import {Buffer} from 'buffer'

import {IS_ANDROID, IS_WEB} from '#/env'
import {type Device, device} from '#/storage'

export type MutableTextStyle = {-readonly [K in keyof TextStyle]: TextStyle[K]}

const WEB_FONT_FAMILIES = `system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif, "Apple Color Emoji", "Segoe UI Emoji"`
let fontStyleElement: unknown = null
let customFontDataCache: Device['customFontData'] | undefined

const factor = 0.0625 // 1 - (15/16)
const fontScaleMultipliers: Record<Device['fontScale'], number> = {
  '-2': 1 - factor * 1, // unused
  '-1': 1 - factor * 1,
  '0': 1, // default
  '1': 1 + factor * 1,
  '2': 1 + factor * 1, // unused
}

export function computeFontScaleMultiplier(scale: Device['fontScale']) {
  return fontScaleMultipliers[scale]
}

export function getFontScale() {
  return device.get(['fontScale']) ?? '0'
}

export function setFontScale(fontScale: Device['fontScale']) {
  device.set(['fontScale'], fontScale)
}

export function getFontFamily() {
  return device.get(['fontFamily']) || 'theme'
}

export function setFontFamily(fontFamily: Device['fontFamily']) {
  device.set(['fontFamily'], fontFamily)
}

export function getCustomFontData() {
  return (customFontDataCache = device.get(['customFontData']) || undefined)
}

export function setCustomFontData(customFontData: Device['customFontData']) {
  device.set(['customFontData'], customFontData)
  customFontDataCache = customFontData
}

/*
 * Unused fonts are commented out, but the files are there if we need them.
 */
export function applyFonts(
  style: MutableTextStyle,
  fontFamily: 'system' | 'theme' | 'customFont',
) {
  if (fontFamily === 'theme') {
    if (IS_ANDROID) {
      style.fontFamily =
        {
          400: 'Inter-Regular',
          500: 'Inter-Medium',
          600: 'Inter-SemiBold',
          700: 'Inter-Bold',
          800: 'Inter-Bold',
          900: 'Inter-Bold',
        }[String(style.fontWeight || '400')] || 'Inter-Regular'

      if (style.fontStyle === 'italic') {
        if (style.fontFamily === 'Inter-Regular') {
          style.fontFamily = 'Inter-Italic'
        } else {
          style.fontFamily += 'Italic'
        }
      }

      /*
       * These are not supported on Android and actually break the styling.
       */
      delete style.fontWeight
      delete style.fontStyle
    } else {
      style.fontFamily = 'InterVariable'

      if (style.fontStyle === 'italic') {
        style.fontFamily += 'Italic'
      }
    }

    if (IS_WEB) {
      // fallback families only supported on web
      style.fontFamily += `, ${WEB_FONT_FAMILIES}`
    }

    /**
     * Disable contextual alternates and emoji overrides in Inter
     * {@link https://developer.mozilla.org/en-US/docs/Web/CSS/font-variant}
     */
    if (IS_WEB) {
      style.fontVariant = (style.fontVariant || []).concat(
        'no-contextual',
        'unicode' as FontVariant, // web supports 'unicode' as a valid value for fontVariant
      )
    } else {
      style.fontVariant = (style.fontVariant || []).concat('no-contextual')
    }
  } else {
    // fallback families only supported on web
    if (IS_WEB) {
      style.fontFamily = style.fontFamily || WEB_FONT_FAMILIES

      // apply custom font only on web
      if (fontFamily === 'customFont') {
        style.fontFamily = 'BsIdbCustomFont, ' + style.fontFamily
      }
      let styleElement = fontStyleElement as HTMLStyleElement | null
      if (styleElement === null) {
        styleElement = document.createElement('style')
        document.head.appendChild(styleElement)
        fontStyleElement = styleElement
      }
      if (customFontDataCache == null && styleElement.dataset.hash) {
        styleElement.dataset.hash = ''
        styleElement.textContent = ''
      }
      if (
        customFontDataCache != null &&
        styleElement.dataset.hash !== customFontDataCache[2]
      ) {
        let decoded = decodeBase85(customFontDataCache[0], 'z85')
        if (!decoded) {
          styleElement.dataset.hash = ''
          styleElement.textContent = ''
        } else {
          if (decoded.length !== customFontDataCache[1]) {
            const resized = Buffer.alloc(customFontDataCache[1])
            decoded.copy(resized, 0, 0, customFontDataCache[1])
            decoded = resized
          }
          const url = URL.createObjectURL(new Blob([new Uint8Array(decoded)]))
          styleElement.dataset.hash = customFontDataCache[2]
          styleElement.textContent = `@font-face{font-family:"BsIdbCustomFont";src:url(${url})}`
        }
      }
    }

    /**
     * Overridden to previous spacing for the `system` font option.
     * https://github.com/bluesky-social/social-app/commit/2419096e2409008b7d71fd6b8f8d0dd5b016e267
     */
    style.letterSpacing = 0.25
  }
}

/**
 * Here only for bundling purposes, not actually used.
 */
export {DO_NOT_USE} from '#/alf/util/unusedUseFonts'
