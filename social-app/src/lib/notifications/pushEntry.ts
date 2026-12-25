import * as Notifications from 'expo-notifications'

import {
  getNotificationPayload,
  type NotificationPayload,
} from '#/lib/notifications/payload'

/**
 * Reads and clears the notification response that launched the app, if any.
 * Web resolves `pushEntry.web.ts` so `expo-notifications` stays out of the web
 * bundle.
 */
export function consumeLastNotificationPayload(
  onClearError: (error: unknown) => void,
): NotificationPayload | null {
  const notificationResponse = Notifications.getLastNotificationResponse()
  if (!notificationResponse) {
    return null
  }

  // Clear the last notification response to ensure it's not used again
  try {
    Notifications.clearLastNotificationResponse()
  } catch (error) {
    onClearError(error)
  }

  return getNotificationPayload(notificationResponse.notification)
}
