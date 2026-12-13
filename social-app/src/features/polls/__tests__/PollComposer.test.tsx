import {createElement as mockCreateElement, type ReactNode} from 'react'
import {
  Pressable as mockPressable,
  Text as mockText,
  View as mockView,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {fireEvent, render, screen} from '@testing-library/react-native'

import {PollComposer} from '#/features/polls/PollComposer'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})
const mockPromptOpen = jest.fn()

jest.mock('#/lib/haptics', () => ({
  useHaptics: () => ({
    tap: jest.fn(),
    confirm: jest.fn(),
    error: jest.fn(),
    success: jest.fn(),
  }),
}))

jest.mock('#/lib/hooks/useNonReactiveCallback', () => ({
  useNonReactiveCallback: (fn: unknown) => fn,
}))

jest.mock('#/lib/hooks/usePermissions', () => ({
  usePhotoLibraryPermission: () => ({
    requestPhotoAccessIfNeeded: jest.fn(),
  }),
}))

jest.mock('#/components/Dialog/sheet-wrapper', () => ({
  useSheetWrapper: () => (p: unknown) => p,
}))

jest.mock('#/lib/media/picker', () => ({
  openPicker: jest.fn(),
}))

jest.mock('#/state/gallery', () => ({
  createComposerImage: jest.fn(),
}))

jest.mock('#/components/Prompt', () => ({
  usePromptControl: () => ({
    open: mockPromptOpen,
    close: jest.fn(),
  }),
  Basic: ({
    title,
    onConfirm,
    confirmButtonCta,
  }: {
    title: string
    onConfirm: () => void
    confirmButtonCta?: string
  }) =>
    mockCreateElement(
      mockView,
      null,
      mockCreateElement(mockText, null, title),
      mockCreateElement(
        mockPressable,
        {testID: 'confirmDiscardPoll', onPress: onConfirm},
        mockCreateElement(mockText, null, confirmButtonCta ?? 'Discard'),
      ),
    ),
}))

jest.mock('#/alf', () => {
  const atoms = new Proxy({}, {get: () => ({})})
  const palette = new Proxy(
    {primary_500: '#1083fe', negative_500: '#e00', white: '#fff'},
    {get: (t, p) => (p in t ? t[p as keyof typeof t] : '#000')},
  )
  return {
    atoms,
    applyFonts: () => {},
    useAlf: () => ({fonts: {family: 'theme', scaleMultiplier: 1}}),
    useTheme: () => ({
      name: 'light',
      palette,
      atoms: new Proxy(
        {text: {color: '#000'}, border_contrast_low: {borderColor: '#ccc'}},
        {get: (t, p) => (p in t ? t[p as keyof typeof t] : {})},
      ),
    }),
  }
})

jest.mock('#/components/Typography', () => ({
  Text: mockText,
}))

jest.mock('#/components/Button', () => ({
  Button: ({
    children,
    onPress,
    label,
  }: {
    children: ReactNode
    onPress?: () => void
    label?: string
  }) =>
    mockCreateElement(
      mockPressable,
      {onPress, accessibilityLabel: label},
      children,
    ),
  ButtonIcon: () => null,
}))

jest.mock('#/components/Menu', () => ({
  Root: ({children}: {children: ReactNode}) => children,
  Trigger: () => null,
  Outer: () => null,
  Group: () => null,
  Item: () => null,
  ItemText: () => null,
}))

jest.mock('#/components/icons/Chevron', () => ({
  ChevronBottom_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/CirclePlus', () => ({
  CirclePlus_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Image', () => ({
  Image_Stroke2_Corner2_Rounded: () => null,
}))
jest.mock('#/components/icons/Times', () => ({
  TimesLarge_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/images/AuthenticatedImage', () => ({
  Image: () => null,
}))
jest.mock('#/components/Toast', () => ({
  show: jest.fn(),
}))

describe('PollComposer', () => {
  beforeEach(() => {
    jest.clearAllMocks()
  })

  it('removes an empty poll immediately without opening confirmation', () => {
    const onRemove = jest.fn()
    render(
      <I18nProvider i18n={i18n}>
        <PollComposer
          poll={{options: [{text: ''}, {text: ''}], durationSeconds: 86400}}
          onChange={jest.fn()}
          onRemove={onRemove}
        />
      </I18nProvider>,
    )

    fireEvent.press(screen.getByLabelText('Remove poll'))

    expect(mockPromptOpen).not.toHaveBeenCalled()
    expect(onRemove).toHaveBeenCalledTimes(1)
  })

  it('requires confirmation before discarding a poll with content', () => {
    const onRemove = jest.fn()
    render(
      <I18nProvider i18n={i18n}>
        <PollComposer
          poll={{
            options: [{text: 'Option A'}, {text: ''}],
            durationSeconds: 86400,
          }}
          onChange={jest.fn()}
          onRemove={onRemove}
        />
      </I18nProvider>,
    )

    fireEvent.press(screen.getByLabelText('Remove poll'))

    expect(mockPromptOpen).toHaveBeenCalledTimes(1)
    expect(onRemove).not.toHaveBeenCalled()

    fireEvent.press(screen.getByTestId('confirmDiscardPoll'))
    expect(onRemove).toHaveBeenCalledTimes(1)
  })
})
