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

jest.mock('#/components/icons/Check', () => ({
  Check_Stroke2_Corner0_Rounded: (props: Record<string, unknown>) =>
    mockCreateElement('MockCheckIcon', {testID: 'pollCheckIcon', ...props}),
}))

jest.mock('#/components/Typography', () => ({
  Text: mockText,
}))

jest.mock('#/alf', () => {
  const atomsMap: Record<string, object> = {
    font_bold: {fontWeight: '700'},
    rounded_full: {borderRadius: 999},
    rounded_md: {borderRadius: 12},
    rounded_sm: {borderRadius: 8},
  }
  const atoms = new Proxy(atomsMap, {
    get: (target, prop: string) => target[prop] ?? {},
  })
  const paletteMap: Record<string, string> = {
    black: '#000000',
    white: '#ffffff',
    primary_500: '#1083fe',
  }
  const palette = new Proxy(paletteMap, {
    get: (target, prop: string) => target[prop] ?? '#000000',
  })
  const theme = {
    scheme: 'light',
    name: 'light',
    palette,
    atoms: new Proxy({}, {get: () => ({})}),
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
  props: {isWithinQuote?: boolean; readOnly?: boolean} = {},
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
  it('keeps the pill button layout for polls without images', () => {
    renderPoll(makePollEmbed())

    expect(screen.queryByTestId('pollImageGrid')).toBeNull()
    expect(screen.queryByTestId('pollOptionCard-0')).toBeNull()
    expect(screen.getByText('Canteen 1')).toBeTruthy()
    expect(screen.getByText('Canteen 2')).toBeTruthy()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()

    fireEvent.press(screen.getByLabelText('Vote for Canteen 1'))
    expect(mockVoteMutate).toHaveBeenCalledWith(
      {post: basePost.uri, option: 0},
      expect.any(Object),
    )
  })

  it('renders the image card grid before voting and votes when pressing a card', () => {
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
    expect(screen.getByTestId('pollOptionCard-0')).toBeTruthy()
    expect(screen.getByTestId('pollOptionCard-1')).toBeTruthy()

    const image = screen.getByTestId('pollOptionImage-0')
    expect(image.props.source).toEqual({uri: LOCAL_BLOB_A})
    expect(image.props.contentFit).toBe('cover')
    expect(image.props.accessibilityLabel).toBe('Canteen 1')
    expect(screen.queryByTestId('pollOptionImage-1')).toBeNull()

    expect(screen.getByText('Canteen 1')).toBeTruthy()
    expect(screen.getByText('Canteen 2')).toBeTruthy()
    expect(screen.queryByText(/%/)).toBeNull()
    expect(screen.getByText(/Vote to see results/)).toBeTruthy()

    fireEvent.press(screen.getByTestId('pollOptionCard-0'))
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

  it('renders result rows with 36x36 thumbnails, percentages, and winner styling after voting or closing', () => {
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
    expect(row0Style.minHeight).toBe(56)
    expect(row0.props.accessibilityLabel).toBe('Canteen 1: 60%, 12 votes')

    const thumb0 = screen.getByTestId('pollResultThumb-0')
    expect(thumb0.props.source).toEqual({uri: LOCAL_BLOB_A})
    expect(thumb0.props.contentFit).toBe('cover')
    const thumb0Style = StyleSheet.flatten(thumb0.props.style) as ViewStyle
    expect(thumb0Style.width).toBe(36)
    expect(thumb0Style.height).toBe(36)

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

  it('keeps quoted and read-only image polls non-interactive with original post prompt', () => {
    renderPoll(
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

    fireEvent.press(screen.getByTestId('pollOptionCard-0'))
    expect(mockVoteMutate).not.toHaveBeenCalled()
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
