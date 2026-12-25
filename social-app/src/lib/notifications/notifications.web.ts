import {useCallback} from 'react'
import {type Client} from '@atproto/lex'

/**
 * Web implementation of the notification helpers. Native push notifications
 * are not available on web; keeping this module free of `expo-notifications`
 * avoids shipping the native SDK in the web bundle.
 */
export type TemporaryPushClient = {
  client: Client
  service: string
}

export const canEnableNativePush = false
export const DEFAULT_PUSH_APP_ID = 'xyz.blueskyweb.app'

export function resolvePushAppId(): string {
  return DEFAULT_PUSH_APP_ID
}

export function useRegisterPushToken() {
  return useCallback(
    (_args: {token: unknown; isAgeRestricted: boolean}) => {},
    [],
  )
}

export function useGetAndRegisterPushToken() {
  return useCallback(
    (_opts?: {isAgeRestricted?: boolean}) => Promise.resolve(undefined),
    [],
  )
}

export function useNotificationsRegistration() {
  // No native notification registration on web.
}

export function useRequestNotificationsPermission() {
  return useCallback(
    (
      _context: 'StartOnboarding' | 'AfterOnboarding' | 'Login' | 'Home',
    ) => Promise.resolve(),
    [],
  )
}

export async function decrementBadgeCount(_by: number) {}
export async function resetBadgeCount() {}
export async function unregisterPushToken(_clients: TemporaryPushClient[]) {}
