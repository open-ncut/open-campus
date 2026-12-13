import {IS_WEB} from '#/env'

/**
 * Share-card generation is web-first. A deployment can force it on or off with
 * `EXPO_PUBLIC_SHARE_CARD`; absent a value, web is on and native is off.
 */
export function resolveShareCardEnabled({
  isWeb,
  flag,
}: {
  isWeb: boolean
  flag: string | undefined
}): boolean {
  if (flag === 'false') return false
  if (flag === 'true') return true
  return isWeb
}

export const SHARE_CARD_ENABLED = resolveShareCardEnabled({
  isWeb: IS_WEB,
  flag: process.env.EXPO_PUBLIC_SHARE_CARD,
})
