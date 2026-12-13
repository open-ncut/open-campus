import {
  createContext as mockCreateContext,
  createElement as mockCreateElement,
  createRef,
  useContext as mockUseContext,
} from 'react'
import {
  StyleSheet,
  Text as mockText,
  View as mockView,
  type ViewStyle,
} from 'react-native'
import {type ViewShotRef} from 'react-native-view-shot'
import {type ThemeName} from '@bsky.app/alf'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {render, screen} from '@testing-library/react-native'

import {type Alf, Context as AlfContext, useAlf as mockUseAlf} from '#/alf'
import {getAccentThemes} from '#/alf/accent'
import {type AccentId} from '#/alf/accentPresets'
import {themes} from '#/alf/themes'
import {ShareCard} from '#/features/shareCard/ShareCard'
import {CONTENT_PADDING} from '#/features/shareCard/ShareCardFrame'
import {type app} from '#/lexicons'

const i18n = setupI18n({locale: 'en', messages: {en: {}}})
i18n.activate('en')

let mockThemeName: ThemeName = 'dim'
let mockAccent: AccentId = 'orange'

jest.mock('#/alf', () => {
  const accentMod =
    jest.requireActual<typeof import('#/alf/accent')>('#/alf/accent')
  const themesMod =
    jest.requireActual<typeof import('#/alf/themes')>('#/alf/themes')
  const ctx = mockCreateContext<Alf>({
    themeName: 'light',
    theme: themesMod.themes.light,
    themes: themesMod.themes,
    fonts: {
      scale: '0',
      scaleMultiplier: 1,
      family: 'theme',
      setFontScale: () => {},
      setFontFamily: () => {},
    },
    flags: {},
  })
  const atomsMap: Record<string, object> = {
    rounded_xs: {borderRadius: 4},
  }
  const atoms = new Proxy(atomsMap, {
    get: (target, prop: string) => target[prop] ?? {},
  })
  return {
    atoms,
    Context: ctx,
    getAccentThemes: accentMod.getAccentThemes,
    useAlf: () => mockUseContext(ctx),
    useTheme: () => mockUseContext(ctx).theme,
  }
})

jest.mock('react-native-view-shot', () => ({
  __esModule: true,
  default: ({children, ...rest}: {children: React.ReactNode}) =>
    mockCreateElement(mockView, rest, children),
}))

jest.mock('react-native-qrcode-styled', () => ({
  __esModule: true,
  default: (props: Record<string, unknown>) =>
    mockCreateElement('MockQRCode', {testID: 'mockQRCode', ...props}),
}))

jest.mock('expo-linear-gradient', () => ({
  LinearGradient: ({children, ...rest}: {children?: React.ReactNode}) =>
    mockCreateElement(mockView, rest, children),
}))

jest.mock('expo-image', () => ({
  Image: (props: Record<string, unknown>) =>
    mockCreateElement('ExpoImage', props),
}))

jest.mock('#/alf/util/useColorModeTheme', () => ({
  useThemeName: () => mockThemeName,
}))

jest.mock('#/state/shell', () => ({
  useThemePrefs: () => ({
    accent: mockAccent,
    colorMode: 'dark',
    darkTheme: mockThemeName,
  }),
}))

jest.mock('#/view/icons/Logo', () => ({
  Logo: (props: Record<string, unknown>) =>
    mockCreateElement('MockLogo', {testID: 'shareCardLogo', ...props}),
}))

jest.mock('#/components/icons/Image', () => ({
  Image_Stroke2_Corner2_Rounded: () => null,
}))

jest.mock('#/components/Typography', () => ({
  Text: mockText,
}))

jest.mock('#/components/Loader', () => ({
  Loader: () => mockCreateElement('MockLoader'),
}))

jest.mock('#/components/verification', () => ({
  useSimpleVerificationState: () => ({showBadge: false, role: 'default'}),
}))

jest.mock('#/components/verification/VerificationCheck', () => ({
  VerificationCheck: () => null,
}))

jest.mock('#/components/RichText', () => ({
  RichText: () => null,
}))

jest.mock('#/components/Post/Embed', () => {
  const actualTypes = jest.requireActual<
    typeof import('#/components/Post/Embed/types')
  >('#/components/Post/Embed/types')
  return {
    ...actualTypes,
    Embed: ({viewContext}: {viewContext?: string}) => {
      const alf = mockUseAlf()
      const t = alf.theme
      return mockCreateElement(mockView, {
        testID: 'capturedEmbedContext',
        accessibilityLabel: `${t.name}|${t.palette.primary_500}|${alf.fonts.family}|${alf.fonts.scale}|${viewContext ?? ''}`,
        style: {borderRadius: 4, borderColor: t.palette.primary_500},
      })
    },
  }
})

function makePost(): app.bsky.feed.defs.PostView {
  return {
    uri: 'at://did:plc:author12345678901234567/app.bsky.feed.post/3poll1',
    cid: 'bafyreipollpostcid',
    author: {
      did: 'did:plc:author12345678901234567',
      handle: 'author.campus.test',
      displayName: 'Campus Author',
    },
    record: {
      $type: 'app.bsky.feed.post',
      text: '',
      createdAt: '2026-12-03T12:00:00.000Z',
    },
    embed: {
      $type: 'social.opencampus.embed.poll#view',
      options: [{text: 'Option A'}, {text: 'Option B'}],
      closesAt: '2026-12-05T12:00:00.000Z',
      isClosed: false,
      showResults: false,
    },
    indexedAt: '2026-12-03T12:00:00.000Z',
  } as unknown as app.bsky.feed.defs.PostView
}

describe('ShareCard user preferences', () => {
  beforeEach(() => {
    mockThemeName = 'dim'
    mockAccent = 'orange'
  })

  it('propagates user theme (dim/dark/light), custom accent, and font preferences to card chrome and embed', async () => {
    const orangeDim = getAccentThemes('orange').dim
    const customAlf: Alf = {
      themeName: 'dim',
      theme: themes.dim,
      themes,
      fonts: {
        scale: '1',
        scaleMultiplier: 1.0625,
        family: 'system',
        setFontScale: jest.fn(),
        setFontFamily: jest.fn(),
      },
      flags: {},
    }

    render(
      <I18nProvider i18n={i18n}>
        <AlfContext.Provider value={customAlf}>
          <ShareCard
            post={makePost()}
            viewRef={createRef<ViewShotRef>()}
            shareUrl="https://campus.local/s/AbCd1234"
          />
        </AlfContext.Provider>
      </I18nProvider>,
    )

    const captured = await screen.findByTestId('capturedEmbedContext')
    expect(captured.props.accessibilityLabel).toBe(
      `dim|${orangeDim.palette.primary_500}|system|1|ShareCard`,
    )

    const embedStyle = StyleSheet.flatten(captured.props.style) as ViewStyle
    expect(embedStyle.borderColor).toBe(orangeDim.palette.primary_500)

    const logo = screen.getByTestId('shareCardLogo')
    expect(logo.props.fill).toBe(orangeDim.palette.primary_500)

    const qr = screen.getByTestId('mockQRCode')
    expect(qr.props.color).toBe(orangeDim.atoms.text.color)

    const actionbar = screen.getByTestId('shareCardActionbar')
    const actionbarStyle = StyleSheet.flatten(
      actionbar.props.style,
    ) as ViewStyle
    expect(actionbarStyle.paddingLeft).toBe(CONTENT_PADDING)
    expect(actionbarStyle.paddingRight).toBe(16)
  })
})
