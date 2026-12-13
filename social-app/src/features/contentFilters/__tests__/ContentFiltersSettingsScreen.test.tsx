import {createElement as mockCreateElement, type ReactNode} from 'react'
import {
  Pressable as mockPressable,
  Text as mockText,
  View as mockView,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {QueryClient, QueryClientProvider} from '@tanstack/react-query'
import {fireEvent, render, screen, waitFor} from '@testing-library/react-native'

import {ContentFiltersSettingsScreen} from '#/features/contentFilters/ContentFiltersSettingsScreen'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

const mockSetContentFilterPref = jest.fn()
const mockResetContentFilterMutation = jest.fn()
const mockRefetchContentFilter = jest.fn()
const mockRefetchPreferences = jest.fn()
const mockUpsertMutedWords = jest.fn()
const mockRemoveMutedWords = jest.fn()
const mockOpenMutedWordsDialog = jest.fn()
const mockToastShow = jest.fn()

let mockContentFilterState = {
  data: {hideUnfollowedSynced: false} as
    {hideUnfollowedSynced: boolean} | undefined,
  isLoading: false,
  isError: false,
}
let mockPreferencesState = {
  data: {
    moderationPrefs: {
      mutedWords: [] as Array<{
        id?: string
        value: string
        targets: string[]
        actorTarget?: string
      }>,
    },
  } as
    | {
        moderationPrefs: {
          mutedWords: Array<{
            id?: string
            value: string
            targets: string[]
            actorTarget?: string
          }>
        }
      }
    | undefined,
  isLoading: false,
  isError: false,
}

jest.mock('../queries', () => ({
  contentFilterPrefQueryKey: ['content-filter', {}, {}],
  useContentFilterPrefQuery: () => ({
    ...mockContentFilterState,
    refetch: mockRefetchContentFilter,
  }),
  useSetContentFilterPrefMutation: () => ({
    mutateAsync: mockSetContentFilterPref,
    variables: undefined,
    isPending: false,
    reset: mockResetContentFilterMutation,
  }),
}))

jest.mock('#/state/queries/preferences', () => ({
  usePreferencesQuery: () => ({
    ...mockPreferencesState,
    refetch: mockRefetchPreferences,
  }),
  useUpsertMutedWordsMutation: () => ({mutateAsync: mockUpsertMutedWords}),
  useRemoveMutedWordsMutation: () => ({mutateAsync: mockRemoveMutedWords}),
}))

jest.mock('#/components/dialogs/Context', () => ({
  useGlobalDialogsControlContext: () => ({
    mutedWordsDialogControl: {open: mockOpenMutedWordsDialog},
  }),
}))

jest.mock('#/lib/haptics', () => ({
  useHaptics: () => ({
    toggle: jest.fn(),
    error: jest.fn(),
  }),
}))

jest.mock('#/logger', () => ({
  logger: {error: jest.fn()},
}))

jest.mock('#/alf', () => {
  const atoms = new Proxy({}, {get: () => ({})})
  const theme = {
    name: 'light',
    palette: new Proxy({}, {get: () => '#000'}),
    atoms: new Proxy({}, {get: () => ({})}),
  }
  return {
    atoms,
    useTheme: () => theme,
  }
})

jest.mock('#/screens/Settings/components/SettingsList', () => ({
  Container: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Group: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Item: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  PressableItem: ({
    children,
    onPress,
    testID,
    label,
  }: {
    children: ReactNode
    onPress?: () => void
    testID?: string
    label?: string
  }) =>
    mockCreateElement(
      mockPressable,
      {onPress, testID, accessibilityLabel: label},
      children,
    ),
  ItemIcon: () => null,
  ItemText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
  BadgeText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
  Chevron: () => null,
  Divider: () => null,
}))

jest.mock('#/components/Layout', () => ({
  Screen: ({children, testID}: {children: ReactNode; testID?: string}) =>
    mockCreateElement(mockView, {testID}, children),
  Content: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockView, null, children),
  Header: {
    Outer: ({children}: {children: ReactNode}) =>
      mockCreateElement(mockView, null, children),
    BackButton: () => null,
    Content: ({children}: {children: ReactNode}) =>
      mockCreateElement(mockView, null, children),
    TitleText: ({children}: {children: ReactNode}) =>
      mockCreateElement(mockText, null, children),
    Slot: () => null,
  },
}))

jest.mock('#/components/forms/Toggle', () => ({
  Item: ({
    children,
    value,
    onChange,
    name,
  }: {
    children: ReactNode
    value?: boolean
    onChange?: (next: boolean) => void
    name?: string
  }) =>
    mockCreateElement(
      mockPressable,
      {testID: `toggle:${name}`, onPress: () => onChange?.(!value)},
      children,
    ),
  Platform: () => null,
}))

jest.mock('#/components/Admonition', () => ({
  Admonition: ({children, type}: {children: ReactNode; type?: string}) =>
    mockCreateElement(
      mockText,
      {testID: `admonition:${type ?? 'info'}`},
      children,
    ),
}))

jest.mock('#/components/Loader', () => ({
  Loader: () => null,
}))

jest.mock('#/components/Toast', () => ({
  show: (...args: unknown[]) => mockToastShow(...args),
}))

jest.mock('#/components/Button', () => ({
  Button: ({
    children,
    onPress,
    disabled,
    testID,
    label,
  }: {
    children: ReactNode
    onPress?: () => void
    disabled?: boolean
    testID?: string
    label?: string
  }) =>
    mockCreateElement(
      mockPressable,
      {
        onPress: disabled ? undefined : onPress,
        testID,
        accessibilityLabel: label,
      },
      children,
    ),
  ButtonIcon: () => null,
  ButtonText: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

jest.mock('#/components/Typography', () => ({
  Text: ({children}: {children: ReactNode}) =>
    mockCreateElement(mockText, null, children),
}))

jest.mock('#/components/icons/Check', () => ({
  Check_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/EyeSlash', () => ({
  EyeSlash_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Filter', () => ({
  Filter_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/components/icons/Plus', () => ({
  PlusSmall_Stroke2_Corner0_Rounded: () => null,
}))

function renderScreen() {
  const queryClient = new QueryClient({
    defaultOptions: {queries: {retry: false}},
  })
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>
        <ContentFiltersSettingsScreen
          route={{
            key: 'ContentFiltersSettings-1',
            name: 'ContentFiltersSettings',
          }}
          navigation={{} as never}
        />
      </I18nProvider>
    </QueryClientProvider>,
  )
}

describe('ContentFiltersSettingsScreen', () => {
  beforeEach(() => {
    mockContentFilterState = {
      data: {hideUnfollowedSynced: false},
      isLoading: false,
      isError: false,
    }
    mockPreferencesState = {
      data: {moderationPrefs: {mutedWords: []}},
      isLoading: false,
      isError: false,
    }
    mockSetContentFilterPref.mockReset()
    mockResetContentFilterMutation.mockReset()
    mockRefetchContentFilter.mockReset()
    mockRefetchPreferences.mockReset()
    mockUpsertMutedWords.mockReset()
    mockRemoveMutedWords.mockReset()
    mockOpenMutedWordsDialog.mockReset()
    mockToastShow.mockReset()
  })

  it('saves hideUnfollowedSynced silently on success and shows error toast on failure', async () => {
    mockSetContentFilterPref.mockResolvedValueOnce({hideUnfollowedSynced: true})

    renderScreen()
    fireEvent.press(screen.getByTestId('toggle:hide_unfollowed_synced'))

    await waitFor(() => {
      expect(mockSetContentFilterPref).toHaveBeenCalledWith({
        hideUnfollowedSynced: true,
      })
    })
    expect(mockToastShow).not.toHaveBeenCalled()

    mockSetContentFilterPref.mockRejectedValueOnce(new Error('network'))
    fireEvent.press(screen.getByTestId('toggle:hide_unfollowed_synced'))

    await waitFor(() => {
      expect(mockToastShow).toHaveBeenCalledWith(
        'Could not save settings. Please try again.',
        {type: 'error'},
      )
    })
    expect(mockResetContentFilterMutation).toHaveBeenCalledTimes(1)
  })

  it('toggles suggested preset muted words and opens full muted words dialog', async () => {
    mockUpsertMutedWords.mockResolvedValueOnce(undefined)

    renderScreen()
    fireEvent.press(screen.getByTestId('presetMutedWord-代课'))

    await waitFor(() => {
      expect(mockUpsertMutedWords).toHaveBeenCalledWith([
        {value: '代课', targets: ['content'], actorTarget: 'all'},
      ])
    })

    fireEvent.press(screen.getByTestId('contentFiltersMutedWordsBtn'))
    expect(mockOpenMutedWordsDialog).toHaveBeenCalledTimes(1)
  })

  it('renders error admonition with retry when loading preferences fails', () => {
    mockContentFilterState = {
      data: undefined,
      isLoading: false,
      isError: true,
    }

    renderScreen()

    expect(screen.getByTestId('admonition:error')).toBeTruthy()
    fireEvent.press(screen.getByTestId('contentFiltersRetryBtn'))
    expect(mockRefetchContentFilter).toHaveBeenCalledTimes(1)
  })
})
