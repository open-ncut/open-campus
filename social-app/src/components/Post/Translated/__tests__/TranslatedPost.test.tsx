import {type Text as RNText, Text} from 'react-native'
import {i18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {act, fireEvent, render, screen} from '@testing-library/react-native'

import {Provider as TranslationProvider} from '#/lib/translation'
import {TranslatedPost} from '#/components/Post/Translated'
import {type app} from '#/lexicons'

const mockMetric = jest.fn()
const mockTranslateText = jest.fn()
const mockLanguagePrefs = {
  primaryLanguage: 'en',
  contentLanguages: ['en'],
  appLanguage: 'en',
}

jest.mock('#/alf', () => ({
  atoms: new Proxy({}, {get: () => ({})}),
  useTheme: () => ({
    name: 'dark',
    scheme: 'dark',
    atoms: {text: {color: '#ffffff'}, text_link: {color: '#1D9BF0'}},
    palette: {},
  }),
  flatten: (style: unknown) => {
    const list = Array.isArray(style) ? style.flat(Infinity) : [style]
    return Object.assign({}, ...list.filter(Boolean))
  },
  web: (style: unknown) => style,
}))

jest.mock('@react-navigation/native', () => ({
  useFocusEffect: () => {},
}))

jest.mock('#/env', () => ({
  IS_IOS: false,
}))

jest.mock('#/analytics', () => ({
  useAnalytics: () => ({metric: mockMetric}),
}))

jest.mock('#/logger', () => ({
  logger: {warn: jest.fn(), error: jest.fn()},
}))

jest.mock('#/state/preferences', () => ({
  useLanguagePrefs: () => mockLanguagePrefs,
}))

jest.mock('#/lib/campus-xrpc', () => {
  class MockCampusXrpcError extends Error {
    code?: string
    status?: number
    constructor(message: string, code?: string, status?: number) {
      super(message)
      this.name = 'CampusXrpcError'
      this.code = code
      this.status = status
    }
  }
  return {
    CampusXrpcError: MockCampusXrpcError,
    useCampusXrpc: () => ({
      client: {agent: {fetchHandler: jest.fn()}},
      hasAuth: true,
    }),
  }
})

jest.mock('#/components/Loader', () => ({Loader: () => null}))

jest.mock('#/components/Typography', () => {
  const {Text} = require('react-native') as {Text: typeof RNText}
  return {Text, Span: Text}
})

jest.mock('#/components/Select', () => ({
  Root: ({children}: {children: React.ReactNode}) => <>{children}</>,
  Trigger: () => null,
  Content: () => null,
  Item: () => null,
  ItemIndicator: () => null,
  ItemText: () => null,
}))

jest.mock('#/lib/translation/api', () => ({
  translateText: (...args: unknown[]) => mockTranslateText(...args),
}))

i18n.loadAndActivate({locale: 'en', messages: {}})

const POST = {
  uri: 'at://did:plc:alice/app.bsky.feed.post/1',
  cid: 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta',
  author: {
    did: 'did:plc:alice',
    handle: 'alice.campus.local',
  },
  record: {
    $type: 'app.bsky.feed.post',
    text: 'マイ セカイ 百景\n✨🍣 穂波 BDパーティー',
    langs: ['ja'],
    createdAt: '2026-11-08T10:46:00.000Z',
  },
  indexedAt: '2026-11-08T10:46:00.000Z',
} as unknown as app.bsky.feed.defs.PostView

function renderPost({
  hideTranslateLink = false,
}: {
  hideTranslateLink?: boolean
} = {}) {
  return render(
    <I18nProvider i18n={i18n}>
      <TranslationProvider>
        <TranslatedPost
          post={POST}
          hideTranslateLink={hideTranslateLink}
          postTextStyle={{fontSize: 17}}>
          <Text testID="originalPostText">マイ セカイ 百景</Text>
        </TranslatedPost>
      </TranslationProvider>
    </I18nProvider>,
  )
}

async function translate() {
  const button = await screen.findByTestId('showTranslationButton')
  await act(async () => {
    mockTranslateText.mockResolvedValue({
      translatedText: 'My Sekai: A Hundred Views',
      targetLanguage: 'en',
      sourceLanguage: 'ja',
    })
    fireEvent.press(button)
    await Promise.resolve()
  })
}

describe('X-style post translation', () => {
  beforeEach(() => {
    jest.clearAllMocks()
  })

  it('shows Show translation above the original and swaps in the translation', async () => {
    renderPost()

    expect(await screen.findByTestId('showTranslationButton')).toBeTruthy()
    expect(screen.getByTestId('originalPostText')).toBeTruthy()
    expect(screen.queryByTestId('translationRating')).toBeNull()

    await translate()

    expect(mockTranslateText).toHaveBeenCalledWith(
      expect.anything(),
      {
        text: POST.record.text,
        targetLanguage: 'en',
      },
      expect.objectContaining({signal: expect.anything()}),
    )
    expect(screen.queryByTestId('originalPostText')).toBeNull()
    expect(screen.getByTestId('postText').props.children).toBe(
      'My Sekai: A Hundred Views',
    )
    expect(screen.getByText('Translated from Japanese')).toBeTruthy()
    expect(screen.getByTestId('showOriginalButton')).toBeTruthy()
    expect(screen.getByText('Rate this translation:')).toBeTruthy()
    expect(screen.getByText('My Sekai: A Hundred Views')).toBeTruthy()
  })

  it('shows the original again from Show original', async () => {
    renderPost()
    await translate()

    act(() => {
      fireEvent.press(screen.getByTestId('showOriginalButton'))
    })

    expect(screen.getByTestId('originalPostText')).toBeTruthy()
    expect(await screen.findByTestId('showTranslationButton')).toBeTruthy()
    expect(screen.queryByTestId('translationRating')).toBeNull()
  })

  it('toggles translation feedback and reports it once per selection', async () => {
    renderPost()
    await translate()

    const good = screen.getByTestId('rateTranslationGood')
    const bad = screen.getByTestId('rateTranslationBad')
    expect(good.props['aria-pressed']).toBe(false)
    expect(bad.props['aria-pressed']).toBe(false)

    act(() => {
      fireEvent.press(good)
    })
    expect(good.props['aria-pressed']).toBe(true)
    expect(mockMetric).toHaveBeenCalledWith('translate:feedback', {
      os: expect.anything(),
      rating: 'good',
      possibleSourceLanguages: ['ja'],
      expectedTargetLanguage: 'en',
      sourceLanguage: 'ja',
    })

    act(() => {
      fireEvent.press(bad)
    })
    expect(good.props['aria-pressed']).toBe(false)
    expect(bad.props['aria-pressed']).toBe(true)
  })

  it('keeps the idle row hidden when the surface only translates from its menu', () => {
    renderPost({hideTranslateLink: true})

    expect(screen.queryByTestId('showTranslationButton')).toBeNull()
    expect(screen.getByTestId('originalPostText')).toBeTruthy()
  })
})
