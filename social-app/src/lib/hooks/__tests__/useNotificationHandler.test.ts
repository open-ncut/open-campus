import {
  isAccountScopedNotificationPayload,
  notificationToURL,
} from '#/lib/hooks/useNotificationHandler'

jest.mock('expo-notifications', () => ({}))
jest.mock('#/lib/hooks/useAccountSwitcher', () => ({
  useAccountSwitcher: jest.fn(),
}))
jest.mock('#/lib/notifications/util', () => ({
  logger: {debug: jest.fn(), error: jest.fn()},
}))
jest.mock('#/lib/routes/navigation', () => ({
  getMessagesNavigationAction: jest.fn(),
}))
jest.mock('#/state/events', () => ({
  emitPushNotificationOpened: jest.fn(),
}))
jest.mock('#/state/messages/current-convo-id', () => ({
  useCurrentConvoId: jest.fn(),
}))
jest.mock('#/state/session', () => ({
  useSession: jest.fn(),
}))
jest.mock('#/state/shell/logged-out', () => ({
  useLoggedOutViewControls: jest.fn(),
}))
jest.mock('#/state/util', () => ({
  useCloseAllActiveElements: jest.fn(),
}))
jest.mock('#/analytics', () => ({
  useAnalytics: jest.fn(),
}))
jest.mock('#/env', () => ({
  IS_ANDROID: false,
  IS_IOS: false,
  OPEN_CAMPUS_CLOSED: false,
}))
jest.mock('#/Navigation', () => ({
  navigateToPath: jest.fn(),
  resetToTab: jest.fn(),
}))
jest.mock('#/routes', () => ({
  router: {matchPath: jest.fn()},
}))

describe('useNotificationHandler helpers', () => {
  it('routes system-notice pushes to /notifications regardless of url', () => {
    expect(
      notificationToURL({
        reason: 'system-notice',
        title: 'Maintenance',
        body: 'Scheduled tonight',
        level: 'info',
        url: 'https://open.oak.md/notices/1',
        recipientDid: 'did:plc:alice',
      }),
    ).toBe('/notifications')

    expect(
      notificationToURL({
        reason: 'system-notice',
        title: 'Warning',
        body: 'Please update',
        level: 'warning',
        recipientDid: 'did:plc:alice',
      }),
    ).toBe('/notifications')
  })

  it('treats system-notice payloads as account-scoped', () => {
    expect(
      isAccountScopedNotificationPayload({
        reason: 'system-notice',
        title: 'Notice',
        body: 'Hello',
        level: 'info',
        recipientDid: 'did:plc:alice',
      }),
    ).toBe(true)

    expect(
      isAccountScopedNotificationPayload({
        reason: 'moderation-inbox',
        recipientDid: 'did:plc:alice',
      }),
    ).toBe(true)

    expect(
      isAccountScopedNotificationPayload({
        reason: 'follow',
        uri: 'at://did:plc:bob/app.bsky.graph.follow/1',
        subject: 'at://did:plc:bob/app.bsky.graph.follow/1',
        recipientDid: 'did:plc:alice',
      }),
    ).toBe(false)
  })

  it('preserves existing routing for other notification reasons', () => {
    expect(
      notificationToURL({
        reason: 'moderation-inbox',
        recipientDid: 'did:plc:alice',
      }),
    ).toBe('/moderation/inbox')

    expect(
      notificationToURL({
        reason: 'chat-message',
        convoId: 'convo-1',
        messageId: '1',
        recipientDid: 'did:plc:alice',
      }),
    ).toBeNull()

    expect(notificationToURL(undefined)).toBeNull()
  })
})
