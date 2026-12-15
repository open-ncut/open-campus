import {createElement as mockCreateElement} from 'react'
import {
  StyleSheet,
  Text as mockText,
  type TextStyle,
  type ViewStyle,
} from 'react-native'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {render} from '@testing-library/react-native'

import {PostEmbedViewContext} from '#/components/Post/Embed/types'
import {PollEmbed} from '#/features/polls/PollEmbed'
import {type app} from '#/lexicons'
export {PollEmbed} from '#/features/polls/PollEmbed'
export {PostEmbedViewContext} from '#/components/Post/Embed/types'
export {I18nProvider} from '@lingui/react'
import {type EmbedType} from '#/types/bsky/post'

const CID_A = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const CID_B = 'bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku'
export const LOCAL_BLOB_A = `http://localhost:3000/blobs/${CID_A}`
export const LOCAL_BLOB_B = `http://localhost:3000/blobs/${CID_B}`

export const i18n = setupI18n({locale: 'en', messages: {en: {}}})

export const mockVoteMutate = jest.fn<
  void,
  [{post: string; option: number}, {onError?: () => void} | undefined]
>()
const mockEndMutate = jest.fn()
export const mockToastShow = jest.fn()
const mockGetPost = jest.fn()
const mockUpdatePostShadow = jest.fn()
const mockPromptOpen = jest.fn()

let mockVotePending = false
export function setMockCurrentAccount(value: {did: string} | undefined) {
  mockCurrentAccount = value
}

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

jest.mock('#/components/Lightbox/state', () => ({
  useLightboxControls: () => ({
    openLightbox: jest.fn(),
    closeLightbox: jest.fn(),
  }),
}))

jest.mock('#/view/shell/BlockDrawerGesture', () => ({
  BlockDrawerGesture: ({children}: {children: React.ReactNode}) => children,
}))

jest.mock('#/components/Typography', () => ({
  Text: mockText,
}))

jest.mock('#/alf', () => {
  const atomsMap: Record<string, object> = {
    border: {borderWidth: 1},
    border_t: {borderTopWidth: 1},
    border_r: {borderRightWidth: 1},
    font_bold: {fontWeight: '700'},
    gap_sm: {gap: 8},
    gap_md: {gap: 12},
    h_full: {height: '100%'},
    mt_sm: {marginTop: 8},
    overflow_hidden: {overflow: 'hidden'},
    w_full: {width: '100%'},
    rounded_full: {borderRadius: 999},
    rounded_lg: {borderRadius: 16},
    rounded_md: {borderRadius: 12},
    rounded_sm: {borderRadius: 8},
    rounded_xl: {borderRadius: 20},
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
    contrast_1000: '#000000',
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
    web: (style: unknown) => style,
    utils: {
      alpha: (color: string, opacity: number) => `${color}@${opacity}`,
    },
  }
})

jest.mock('expo-image', () => ({
  Image: (props: Record<string, unknown>) =>
    mockCreateElement('ExpoImage', props),
}))

export const basePost = {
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

export function makePollEmbed(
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

export function renderPoll(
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
  setMockCurrentAccount({did: 'did:plc:viewer12345678901234567'})
})

afterEach(() => {
  jest.clearAllTimers()
  jest.useRealTimers()
})

