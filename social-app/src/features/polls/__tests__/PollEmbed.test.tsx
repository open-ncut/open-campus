import {createElement as mockCreateElement} from 'react'
import {
  StyleSheet,
  Text as mockText,
  type TextStyle,
  type ViewStyle,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {fireEvent, render, screen} from '@testing-library/react-native'

import {PostEmbedViewContext} from '#/components/Post/Embed/types'
import {PollEmbed} from '#/features/polls/PollEmbed'
import {type app} from '#/lexicons'
import {type EmbedType} from '#/types/bsky/post'

const CID_A = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const CID_B = 'bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku'
const LOCAL_BLOB_A = `http://localhost:3000/blobs/${CID_A}`
const LOCAL_BLOB_B = `http://localhost:3000/blobs/${CID_B}`

const i18n = setupI18n({locale: 'en', messages: {en: {}}})

const mockVoteMutate = jest.fn<
  void,
  [{post: string; option: number}, {onError?: () => void} | undefined]
>()
const mockEndMutate = jest.fn()
const mockToastShow = jest.fn()
const mockGetPost = jest.fn()
const mockUpdatePostShadow = jest.fn()
const mockPromptOpen = jest.fn()

let mockVotePending = false
let mockCurrentAccount: {did: string} | undefined = {
  did: 'did:plc:viewer12345678901234567',
}

jest.mock('@tanstack/react-query', () => ({
  useQueryClient: () => ({}),
}))

jest.mock('#/lib/haptics', () => ({
  useHaptics: () => ({
    tap: jest.fn(),
    confirm: jest.fn(),
    error: jest.fn(),
    success: jest.fn(),
  }),
}))

jest.mock('#/state/cache/post-shadow', () => ({
  updatePostShadow: (...args: unknown[]) => mockUpdatePostShadow(...args),
}))

jest.mock('#/features/polls/queries', () => ({
  useVotePollMutation: () => ({
    mutate: mockVoteMutate,
    isPending: mockVotePending,
  }),
  useEndPollMutation: () => ({
    mutate: mockEndMutate,
    isPending: false,
  }),
}))

jest.mock('#/state/queries/post', () => ({
  useGetPost: () => mockGetPost,
}))

jest.mock('#/state/session', () => ({
  useSession: () => ({currentAccount: mockCurrentAccount}),
  useRequireAuth: () => (fn: () => void) => fn(),
}))

jest.mock('#/components/hooks/dates', () => ({
  useFormatDistance: () => () => '2 hours',
}))

jest.mock('#/components/Prompt', () => ({
  usePromptControl: () => ({open: mockPromptOpen, close: jest.fn()}),
  Basic: () => null,
}))

jest.mock('#/components/Toast', () => ({
  show: (...args: unknown[]) => mockToastShow(...args),
}))

jest.mock('#/components/icons/Circle', () => ({
  CircleCheck_Stroke2_Corner0_Rounded: (props: Record<string, unknown>) =>
    mockCreateElement('MockCircleCheckIcon', {
      testID: 'pollCheckIcon',
      ...props,
    }),
}))

jest.mock('#/components/icons/Image', () => ({
  Image_Stroke2_Corner2_Rounded: (props: Record<string, unknown>) =>
    mockCreateElement('MockImageIcon', props),
}))

jest.mock('#/components/Typography', () => ({
  Text: mockText,
}))

jest.mock('#/alf', () => {
  const atomsMap: Record<string, object> = {
    border: {borderWidth: 1},
    font_bold: {fontWeight: '700'},
    rounded_full: {borderRadius: 999},
    rounded_md: {borderRadius: 12},
    rounded_sm: {borderRadius: 8},
    rounded_xs: {borderRadius: 4},
  }
  const atoms = new Proxy(atomsMap, {
    get: (target, prop: string) => target[prop] ?? {},
  })
  const paletteMap: Record<string, string> = {
    black: '#000000',
    white: '#ffffff',
    contrast_100: '#dce2ea',
    contrast_200: '#313f54',
    contrast_400: '#6f8197',
    primary_500: '#1083fe',
  }
  const palette = new Proxy(paletteMap, {
    get: (target, prop: string) => target[prop] ?? '#000000',
  })
  const themeAtomsMap: Record<string, object> = {
    text: {color: '#000000'},
    bg_contrast_25: {backgroundColor: '#f9fafb'},
    bg_contrast_50: {backgroundColor: '#eff2f6'},
    border_contrast_low: {borderColor: '#d4dbe4'},
  }
  const theme = {
    scheme: 'light',
    name: 'light',
    palette,
    atoms: new Proxy(themeAtomsMap, {
      get: (target, prop: string) => target[prop] ?? {},
    }),
  }
  return {
    atoms,
    useTheme: () => theme,
    utils: {
      alpha: (color: string, opacity: number) => `${color}@${opacity}`,
    },
  }
})

jest.mock('expo-image', () => ({
  Image: (props: Record<string, unknown>) =>
    mockCreateElement('ExpoImage', props),
}))

const basePost = {
  uri: 'at://did:plc:author12345678901234567/app.bsky.feed.post/3poll1',
  cid: 'bafyreipollpostcid',
  author: {
    did: 'did:plc:author12345678901234567',
    handle: 'author.campus.test',
  },
  record: {
    $type: 'app.bsky.feed.post',
    text: 'Lunch?',
    createdAt: '2026-12-03T12:00:00.000Z',
  },
  indexedAt: '2026-12-03T12:00:00.000Z',
} as unknown as app.bsky.feed.defs.PostView

function makePollEmbed(
  overrides: Partial<EmbedType<'poll'>['view']> = {},
): EmbedType<'poll'> {
  return {
    type: 'poll',
    view: {
      $type: 'social.opencampus.embed.poll#view',
      options: [{text: 'Canteen 1'}, {text: 'Canteen 2'}],
      closesAt: '2026-12-05T12:00:00.000Z',
      isClosed: false,
      showResults: false,
      ...overrides,
    },
  }
}

function renderPoll(
  embed: EmbedType<'poll'>,
  props: {
    isWithinQuote?: boolean
    readOnly?: boolean
    viewContext?: PostEmbedViewContext
  } = {},
) {
  return render(
    <I18nProvider i18n={i18n}>
      <PollEmbed embed={embed} post={basePost} {...props} />
    </I18nProvider>,
  )
}

beforeEach(() => {
  jest.useFakeTimers()
  jest.clearAllMocks()
  mockVotePending = false
  mockCurrentAccount = {did: 'did:plc:viewer12345678901234567'}
})

afterEach(() => {
  jest.clearAllTimers()
  jest.useRealTimers()
})

describe('PollEmbed', () => {
  it('renders 4px sharp option buttons for polls without images', () => {
    renderPoll(makePollEmbed())

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()
    expect(screen.queryByTestId('pollOptionCard-0')).toBeNull()

    const btn0Style = StyleSheet.flatten(
      screen.getByTestId('pollOptionBtn-0').props.style,
    ) as ViewStyle
    expect(btn0Style.borderRadius).toBe(4)
    expect(btn0Style.borderColor).toBe('#1083fe')

    expect(screen.getByText('Canteen 1')).toBeTruthy()
    expect(screen.getByText('Canteen 2')).toBeTruthy()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()

    fireEvent.press(screen.getByLabelText('Vote for Canteen 1'))
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )
  })

  it('renders 4px sharp image cards before voting and votes when pressing a card', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
          },
          {
            text: 'Canteen 2',
          },
        ],
      }),
    )

    expect(screen.getByTestId('pollImageGrid')).toBeTruthy()
    const card0 = screen.getByTestId('pollOptionCard-0')
    const card1 = screen.getByTestId('pollOptionCard-1')
    expect((StyleSheet.flatten(card0.props.style) as ViewStyle).borderRadius).toBe(4)
    expect((StyleSheet.flatten(card1.props.style) as ViewStyle).borderRadius).toBe(4)

    const image = screen.getByTestId('pollOptionImage-0')
    expect(image.props.source).toEqual({uri: LOCAL_BLOB_A})
    expect(image.props.contentFit).toBe('cover')
    expect(image.props.accessibilityLabel).toBe('Canteen 1')
    expect(screen.queryByTestId('pollOptionImage-1')).toBeNull()

    expect(screen.getByText('Canteen 1')).toBeTruthy()
    expect(screen.getByText('Canteen 2')).toBeTruthy()
    expect(screen.queryByText(/%/)).toBeNull()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()

    fireEvent.press(card0)
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )

    const onError = mockVoteMutate.mock.calls[0]?.[1]?.onError
    expect(onError).toBeDefined()
    onError?.()
    expect(mockToastShow).toHaveBeenCalledWith(
      'Could not vote. Please try again.',
      {type: 'error'},
    )
  })

  it('renders 4px sharp bordered result tracks and highlights the selected option in text-only polls', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {text: 'Better', votes: 26},
          {text: 'Worse', votes: 36},
          {text: 'No difference', votes: 38},
        ],
        totalVotes: 100,
        showResults: true,
        isClosed: true,
        viewerVote: 1,
      }),
    )

    const row0 = screen.getByTestId('pollResultRow-0')
    const row0Style = StyleSheet.flatten(row0.props.style) as ViewStyle
    expect(row0Style.minHeight).toBe(38)
    expect(row0Style.borderRadius).toBe(4)
    expect(row0Style.borderWidth).toBe(1)
    expect(row0Style.borderColor).toBe('#d4dbe4')

    const row1Style = StyleSheet.flatten(
      screen.getByTestId('pollResultRow-1').props.style,
    ) as ViewStyle
    expect(row1Style.borderRadius).toBe(4)
    expect(row1Style.borderColor).toBe('#1083fe')

    const bar0Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-0').props.style,
    ) as ViewStyle
    const bar1Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-1').props.style,
    ) as ViewStyle
    const bar2Style = StyleSheet.flatten(
      screen.getByTestId('pollResultBar-2').props.style,
    ) as ViewStyle
    expect(bar0Style.backgroundColor).toBe('#dce2ea')
    expect(bar1Style.backgroundColor).toBe('#1083fe@0.18')
    expect(bar2Style.backgroundColor).toBe('#1083fe@0.34')

    expect(screen.getByTestId('pollCheckIcon')).toBeTruthy()
    expect(screen.getByText('26%')).toBeTruthy()
    expect(screen.getByText('36%')).toBeTruthy()
    expect(screen.getByText('38%')).toBeTruthy()

    const winnerTextStyle = StyleSheet.flatten(
      screen.getByText('No difference').props.style,
    ) as TextStyle
    const selectedTextStyle = StyleSheet.flatten(
      screen.getByText('Worse').props.style,
    ) as TextStyle
    const loserTextStyle = StyleSheet.flatten(
      screen.getByText('Better').props.style,
    ) as TextStyle
    expect(winnerTextStyle.fontWeight).toBe('700')
    expect(selectedTextStyle.color).toBe('#1083fe')
    expect(loserTextStyle.fontWeight).toBeUndefined()
  })

  it('renders 4px sharp image result cards with flush 60px thumbnails, selected border, percentages, and winner styling', () => {
    renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            votes: 12,
            image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
          },
          {
            text: 'Canteen 2',
            votes: 8,
            image: {thumb: LOCAL_BLOB_B, fullsize: LOCAL_BLOB_B},
          },
        ],
        totalVotes: 20,
        showResults: true,
        isClosed: true,
        viewerVote: 1,
      }),
    )

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()

    const row0 = screen.getByTestId('pollResultRow-0')
    const row0Style = StyleSheet.flatten(row0.props.style) as ViewStyle
    expect(row0Style.minHeight).toBe(60)
    expect(row0Style.borderRadius).toBe(4)
    expect(row0.props.accessibilityLabel).toBe('Canteen 1: 60%, 12 votes')

    const row1 = screen.getByTestId('pollResultRow-1')
    const row1Style = StyleSheet.flatten(row1.props.style) as ViewStyle
    expect(row1Style.borderRadius).toBe(4)
    expect(row1Style.borderColor).toBe('#1083fe')

    const thumb0 = screen.getByTestId('pollResultThumb-0')
    expect(thumb0.props.source).toEqual({uri: LOCAL_BLOB_A})
    expect(thumb0.props.contentFit).toBe('cover')

    expect(screen.getByTestId('pollResultThumb-1')).toBeTruthy()
    expect(screen.getByTestId('pollCheckIcon')).toBeTruthy()
    expect(screen.getByText('60%')).toBeTruthy()
    expect(screen.getByText('40%')).toBeTruthy()
    expect(screen.getByText(/Final results/)).toBeTruthy()

    const winnerTextStyle = StyleSheet.flatten(
      screen.getByText('Canteen 1').props.style,
    ) as TextStyle
    const loserTextStyle = StyleSheet.flatten(
      screen.getByText('Canteen 2').props.style,
    ) as TextStyle
    expect(winnerTextStyle.fontWeight).toBe('700')
    expect(loserTextStyle.fontWeight).toBeUndefined()
  })

  it('keeps quoted and ShareCard polls non-interactive without fading or leaking End poll', () => {
    mockCurrentAccount = {did: basePost.author.did}

    const {rerender} = renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
          },
          {
            text: 'Canteen 2',
            image: {thumb: LOCAL_BLOB_B, fullsize: LOCAL_BLOB_B},
          },
        ],
      }),
      {isWithinQuote: true},
    )

    expect(screen.getByTestId('pollImageGrid')).toBeTruthy()
    expect(screen.getByText(/Open the original post to vote/)).toBeTruthy()
    expect(screen.queryByText('End poll')).toBeNull()

    fireEvent.press(screen.getByTestId('pollOptionCard-0'))
    expect(mockVoteMutate).not.toHaveBeenCalled()

    rerender(
      <I18nProvider i18n={i18n}>
        <PollEmbed
          post={basePost}
          embed={makePollEmbed()}
          viewContext={PostEmbedViewContext.ShareCard}
        />
      </I18nProvider>,
    )

    expect(screen.queryByText('End poll')).toBeNull()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()
    const shareBtnStyle = StyleSheet.flatten(
      screen.getByTestId('pollOptionBtn-0').props.style,
    ) as ViewStyle
    expect(shareBtnStyle.opacity).toBeUndefined()
  })

  it('falls back to text when image URLs are external or fail to load', () => {
    const {rerender} = renderPoll(
      makePollEmbed({
        options: [
          {
            text: 'Canteen 1',
            image: {
              thumb: 'https://cdn.bsky.app/img/feed_thumbnail/plain/did/x',
              fullsize: 'https://cdn.bsky.app/img/feed_fullsize/plain/did/x',
            },
          },
          {text: 'Canteen 2'},
        ],
      }),
    )

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()
    expect(screen.UNSAFE_queryAllByType('ExpoImage' as never)).toHaveLength(0)

    rerender(
      <I18nProvider i18n={i18n}>
        <PollEmbed
          post={basePost}
          embed={makePollEmbed({
            options: [
              {
                text: 'Canteen 1',
                image: {thumb: LOCAL_BLOB_A, fullsize: LOCAL_BLOB_A},
              },
              {text: 'Canteen 2'},
            ],
          })}
        />
      </I18nProvider>,
    )

    expect(screen.getByTestId('pollImageGrid')).toBeTruthy()
    fireEvent(screen.getByTestId('pollOptionImage-0'), 'error')

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()
    expect(screen.UNSAFE_queryAllByType('ExpoImage' as never)).toHaveLength(0)
    fireEvent.press(screen.getByLabelText('Vote for Canteen 1'))
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )
  })
})
