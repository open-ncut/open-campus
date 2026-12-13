import {createElement as mockCreateElement, type ReactNode} from 'react'
import {
  Pressable as mockPressable,
  type StyleProp,
  StyleSheet,
  Text as mockText,
  View as mockView,
  type ViewStyle,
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

jest.mock('#/components/hooks/useInteractionState', () => ({
  useInteractionState: () => ({
    state: false,
    onIn: jest.fn(),
    onOut: jest.fn(),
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
  const atomsMap: Record<string, object> = {
    rounded_xs: {borderRadius: 4},
    rounded_2xs: {borderRadius: 2},
  }
  const atoms = new Proxy(atomsMap, {
    get: (target, prop: string) => target[prop] ?? {},
  })
  const palette = new Proxy(
    {
      primary_25: '#eef6ff',
      primary_500: '#1083fe',
      negative_500: '#e00',
      white: '#fff',
      black: '#000',
    },
    {get: (t, p) => (p in t ? t[p as keyof typeof t] : '#000')},
  )
  return {
    atoms,
    applyFonts: () => {},
    web: (s: unknown) => s,
    utils: {
      alpha: (color: string, opacity: number) => `${color}@${opacity}`,
    },
    useAlf: () => ({fonts: {family: 'theme', scaleMultiplier: 1}}),
    useTheme: () => ({
      name: 'light',
      palette,
      atoms: new Proxy(
        {
          bg: {backgroundColor: '#fff'},
          bg_contrast_50: {backgroundColor: '#eff2f6'},
          text: {color: '#000'},
          border_contrast_low: {borderColor: '#ccc'},
          border_contrast_medium: {borderColor: '#999'},
        },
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
    style,
  }: {
    children: ReactNode
    onPress?: () => void
    label?: string
    style?: StyleProp<ViewStyle>
  }) =>
    mockCreateElement(
      mockPressable,
      {onPress, accessibilityLabel: label, style},
      children,
    ),
  ButtonIcon: () => null,
  ButtonText: mockText,
}))

jest.mock('#/components/Select', () => ({
  Root: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, {testID: 'mockSelectRoot'}, children),
  Trigger: ({
    children,
    label,
  }: {
    children:
      | ReactNode
      | ((arg: {
          props: {accessibilityLabel: string; onPress: () => void}
          state: {hovered: boolean; focused: boolean; pressed: boolean}
        }) => ReactNode)
    label: string
  }) =>
    typeof children === 'function'
      ? children({
          props: {accessibilityLabel: label, onPress: () => {}},
          state: {hovered: false, focused: false, pressed: false},
        })
      : children,
  Content: () => null,
  Item: () => null,
  ItemIndicator: () => null,
  ItemText: () => null,
}))

jest.mock('#/components/icons/Chevron', () => ({
  ChevronBottom_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Image', () => ({
  Image_Stroke2_Corner2_Rounded: () => null,
}))
jest.mock('#/components/icons/Plus', () => ({
  PlusLarge_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Times', () => ({
  TimesLarge_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Trash', () => ({
  Trash_Stroke2_Corner0_Rounded: () => null,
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

  it('uses unified 4px sharp corners across composer buttons and duration triggers', () => {
    render(
      <I18nProvider i18n={i18n}>
        <PollComposer
          poll={{options: [{text: ''}, {text: ''}], durationSeconds: 86400}}
          onChange={jest.fn()}
          onRemove={jest.fn()}
        />
      </I18nProvider>,
    )

    const addBtnStyle = StyleSheet.flatten(
      screen.getByLabelText('Add option').props.style,
    ) as ViewStyle
    const removeBtnStyle = StyleSheet.flatten(
      screen.getByLabelText('Remove poll').props.style,
    ) as ViewStyle
    const daysTriggerStyle = StyleSheet.flatten(
      screen.getByLabelText('Days 1').props.style,
    ) as ViewStyle

    expect(addBtnStyle.borderRadius).toBe(4)
    expect(removeBtnStyle.borderRadius).toBe(4)
    expect(daysTriggerStyle.borderRadius).toBe(4)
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
