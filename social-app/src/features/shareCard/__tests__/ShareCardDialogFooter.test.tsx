import {createElement as mockCreateElement} from 'react'
import {
  Pressable as mockPressable,
  Text as mockText,
  View as mockView,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {fireEvent, render, screen} from '@testing-library/react-native'

import {ShareCardDialogFooter} from '#/features/shareCard/ShareCardDialogFooter'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})
i18n.activate('en')

let mockGtPhone = true

jest.mock('#/env', () => ({
  IS_WEB: true,
}))

jest.mock('#/alf', () => {
  const themesMod =
    jest.requireActual<typeof import('#/alf/themes')>('#/alf/themes')
  const atoms = new Proxy(
    {},
    {
      get: () => ({}),
    },
  )
  return {
    atoms,
    useTheme: () => themesMod.themes.light,
    useBreakpoints: () => ({gtPhone: mockGtPhone, gtMobile: mockGtPhone}),
    web: (s: unknown) => s,
    native: () => undefined,
  }
})

jest.mock('#/components/Typography', () => ({
  Text: mockText,
}))

jest.mock('#/components/Loader', () => ({
  Loader: () => mockCreateElement('MockLoader', {testID: 'mockLoader'}),
}))

jest.mock('#/components/icons/ArrowShareRight', () => ({
  ArrowShareRight_Stroke2_Corner2_Rounded: () => null,
}))
jest.mock('#/components/icons/ChainLink', () => ({
  ChainLink_Stroke2_Corner0_Rounded: () =>
    mockCreateElement('MockChainIcon', {testID: 'mockChainIcon'}),
}))
jest.mock('#/components/icons/Check', () => ({
  CheckThick_Stroke2_Corner0_Rounded: () =>
    mockCreateElement('MockCheckIcon', {testID: 'mockCheckIcon'}),
}))
jest.mock('#/components/icons/Download', () => ({
  Download_Stroke2_Corner0_Rounded: () =>
    mockCreateElement('MockDownloadIcon', {testID: 'mockDownloadIcon'}),
}))
jest.mock('#/components/icons/FloppyDisk', () => ({
  FloppyDisk_Stroke2_Corner0_Rounded: () => null,
}))

jest.mock('#/components/Button', () => ({
  Button: ({
    children,
    testID,
    disabled,
    onPress,
    label,
  }: {
    children: React.ReactNode
    testID?: string
    disabled?: boolean
    onPress?: () => void
    label: string
  }) =>
    mockCreateElement(
      mockPressable,
      {
        testID,
        accessibilityLabel: label,
        accessibilityState: {disabled: Boolean(disabled)},
        disabled,
        onPress,
      },
      children,
    ),
  ButtonIcon: ({icon: Icon}: {icon: React.ComponentType}) =>
    mockCreateElement(Icon),
  ButtonText: ({children}: {children: React.ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

jest.mock('#/components/Admonition', () => ({
  Outer: ({children, type}: {children: React.ReactNode; type?: string}) =>
    mockCreateElement(mockView, {testID: `admonition-${type ?? 'info'}`}, children),
  Row: ({children}: {children: React.ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Icon: () => null,
  Content: ({children}: {children: React.ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Text: ({children}: {children: React.ReactNode}) =>
    mockCreateElement(mockText, null, children),
  Button: ({
    children,
    testID,
    onPress,
  }: {
    children: React.ReactNode
    testID?: string
    onPress?: () => void
  }) => mockCreateElement(mockPressable, {testID, onPress}, children),
}))

function renderFooter(
  overrides: Partial<React.ComponentProps<typeof ShareCardDialogFooter>> = {},
) {
  const props: React.ComponentProps<typeof ShareCardDialogFooter> = {
    hasAuth: true,
    isLinkPending: false,
    isMediaPending: false,
    isError: false,
    error: null,
    shareUrl: 'https://campus.local/s/AbCd1234',
    copied: false,
    busy: null,
    actionsDisabled: false,
    onLogin: jest.fn(),
    onRetry: jest.fn(),
    onSave: jest.fn(),
    onShare: jest.fn(),
    onCopyLink: jest.fn(),
    ...overrides,
  }
  render(
    <I18nProvider i18n={i18n}>
      <ShareCardDialogFooter {...props} />
    </I18nProvider>,
  )
  return props
}

describe('ShareCardDialogFooter', () => {
  beforeEach(() => {
    mockGtPhone = true
  })

  it('shows in-button preparation feedback without extra layout rows', () => {
    renderFooter({
      isLinkPending: true,
      shareUrl: '',
      actionsDisabled: true,
    })

    expect(screen.getByText('Generating share link...')).toBeTruthy()
    const downloadBtnProps = screen.getByTestId('shareCardDownloadBtn')
      .props as {accessibilityState?: {disabled?: boolean}}
    expect(downloadBtnProps.accessibilityState?.disabled).toBe(true)
  })

  it('shows ready download and copy link actions and reflects copied state', () => {
    const props = renderFooter({copied: false})

    expect(screen.getByText('Download image')).toBeTruthy()
    expect(screen.getByText('Copy link')).toBeTruthy()
    expect(screen.getByTestId('mockChainIcon')).toBeTruthy()

    fireEvent.press(screen.getByTestId('shareCardDownloadBtn'))
    expect(props.onSave).toHaveBeenCalledTimes(1)

    fireEvent.press(screen.getByTestId('shareCardCopyLinkBtn'))
    expect(props.onCopyLink).toHaveBeenCalledTimes(1)

    render(
      <I18nProvider i18n={i18n}>
        <ShareCardDialogFooter {...props} copied={true} />
      </I18nProvider>,
    )
    expect(screen.getByText('Link copied')).toBeTruthy()
    expect(screen.getAllByTestId('mockCheckIcon').length).toBeGreaterThan(0)
  })

  it('renders inline error admonition with working Retry action', () => {
    const props = renderFooter({
      isError: true,
      error: new Error('Daily share limit reached'),
      shareUrl: '',
      actionsDisabled: true,
    })

    expect(screen.getByTestId('admonition-error')).toBeTruthy()
    expect(screen.getByText('Daily share limit reached')).toBeTruthy()
    fireEvent.press(screen.getByTestId('shareCardRetryBtn'))
    expect(props.onRetry).toHaveBeenCalledTimes(1)
  })

  it('renders inline info admonition with Sign in action when logged out', () => {
    const props = renderFooter({
      hasAuth: false,
      shareUrl: '',
      actionsDisabled: true,
    })

    expect(screen.getByTestId('admonition-info')).toBeTruthy()
    fireEvent.press(screen.getByTestId('shareCardLoginBtn'))
    expect(props.onLogin).toHaveBeenCalledTimes(1)
  })
})
