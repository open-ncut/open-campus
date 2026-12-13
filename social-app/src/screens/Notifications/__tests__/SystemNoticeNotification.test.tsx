import {StyleSheet} from 'react-native'
import {describe, expect, it, jest} from '@jest/globals'
import {render} from '@testing-library/react-native'

import {SystemNoticeNotification} from '#/screens/Notifications/components/NotificationItem/kinds/systemNotice'

const mockRootProps = jest.fn()

jest.mock('@lingui/react', () => ({
  useLingui: () => ({
    _: (value: {message: string}) => value.message,
    i18n: {_: (value: {message: string}) => value.message},
  }),
  Trans: ({
    children,
    message,
    values,
  }: {
    children?: React.ReactNode
    message?: string
    values?: Record<string, string>
  }) => {
    if (message) {
      return message.replace(
        /\{(\w+)\}/g,
        (_, key: string) => values?.[key] ?? '',
      )
    }
    return children ?? null
  },
}))

jest.mock('#/alf', () => ({
  atoms: new Proxy({}, {get: () => ({})}),
  useTheme: () => ({
    name: 'light',
    palette: {
      primary_25: '#EEF5FF',
      primary_50: '#E5F0FF',
      primary_500: '#006AFF',
      negative_50: '#FEE7EC',
      negative_500: '#E91646',
    },
    atoms: {
      bg: {backgroundColor: '#FFFFFF'},
      text: {color: '#000000'},
      text_contrast_medium: {color: '#666666'},
    },
  }),
}))

jest.mock('#/components/Typography', () => {
  const {Text: MockText} = require('react-native')
  return {
    Text: ({children, ...props}: {children?: React.ReactNode}) => (
      <MockText {...props}>{children}</MockText>
    ),
  }
})

jest.mock('#/components/icons/CircleInfo', () => {
  const {View: MockView} = require('react-native')
  return {
    CircleInfo_Stroke2_Corner0_Rounded: ({
      testID,
      fill,
    }: {
      testID?: string
      fill?: string
    }) => <MockView testID={testID} accessibilityValue={{text: fill}} />,
  }
})

jest.mock('#/components/icons/Warning', () => {
  const {View: MockView} = require('react-native')
  return {
    Warning_Stroke2_Corner0_Rounded: ({
      testID,
      fill,
    }: {
      testID?: string
      fill?: string
    }) => <MockView testID={testID} accessibilityValue={{text: fill}} />,
  }
})

jest.mock('#/screens/Notifications/components/NotificationItem/Item', () => {
  const {Text: MockText, View: MockView} = require('react-native')
  return {
    AVATAR_SIZE: 42,
    ROW_GAP: 12,
    ROW_GUTTER: 12,
    useRowBackgroundColor: (isRead: boolean) =>
      isRead ? '#FFFFFF' : '#EEF5FF',
    Root: ({
      children,
      testID,
      ...props
    }: {
      children: React.ReactNode
      testID?: string
      href: string
      isRead: boolean
      label?: string
      hint?: string
      accessibilityRole?: string
    }) => {
      mockRootProps({testID, ...props})
      return <MockView testID={testID}>{children}</MockView>
    },
    Content: ({children}: {children: React.ReactNode}) => (
      <MockView>{children}</MockView>
    ),
    PrimaryText: ({children}: {children: React.ReactNode}) => (
      <MockText>{children}</MockText>
    ),
    SecondaryText: ({children}: {children: React.ReactNode}) => (
      <MockText>{children}</MockText>
    ),
    Timestamp: ({date}: {date: string}) => (
      <MockText testID="system-notice-timestamp">{date}</MockText>
    ),
  }
})

describe('SystemNoticeNotification', () => {
  it('renders an unread info notice without a url as a non-navigating row', () => {
    mockRootProps.mockClear()
    const screen = render(
      <SystemNoticeNotification
        notification={{
          id: 'notice-info',
          type: 'systemNotice',
          isRead: false,
          indexedAt: '2026-10-08T11:00:00.000Z',
          count: 1,
          title: 'Sync restored',
          body: 'Campus feed sync is back to normal.',
          level: 'info',
        }}
      />,
    )

    expect(mockRootProps).not.toHaveBeenCalled()
    expect(screen.getByText('Sync restored')).toBeTruthy()
    expect(screen.getByText('Campus feed sync is back to normal.')).toBeTruthy()
    expect(screen.getByTestId('system-notice-timestamp')).toBeTruthy()
    expect(screen.getByTestId('system-notice-icon-info')).toBeTruthy()
    expect(screen.queryByTestId('system-notice-icon-warning')).toBeNull()

    const row = screen.getByTestId('notification-systemNotice-notice-info')
    expect(row.type).toBe('View')
    expect(row.props.accessibilityRole).toBe('text')
    expect(StyleSheet.flatten(row.props.style)).toMatchObject({
      backgroundColor: '#EEF5FF',
    })
  })

  it('renders a warning notice with a url using Item.Root', () => {
    mockRootProps.mockClear()
    const screen = render(
      <SystemNoticeNotification
        notification={{
          id: 'notice-warn',
          type: 'systemNotice',
          isRead: true,
          indexedAt: '2026-10-08T10:00:00.000Z',
          count: 1,
          title: 'Scheduled maintenance',
          body: 'Service will restart at midnight.',
          level: 'warning',
          url: 'https://open.oak.md/status/maintenance',
        }}
      />,
    )

    expect(mockRootProps).toHaveBeenCalledWith(
      expect.objectContaining({
        testID: 'notification-systemNotice-notice-warn',
        href: 'https://open.oak.md/status/maintenance',
        isRead: true,
        accessibilityRole: 'link',
      }),
    )
    expect(screen.getByText('Scheduled maintenance')).toBeTruthy()
    expect(screen.getByText('Service will restart at midnight.')).toBeTruthy()
    expect(screen.getByTestId('system-notice-timestamp')).toBeTruthy()
    expect(screen.getByTestId('system-notice-icon-warning')).toBeTruthy()
    expect(screen.queryByTestId('system-notice-icon-info')).toBeNull()
    expect(screen.getByText('Open link (open.oak.md)')).toBeTruthy()
  })
})
