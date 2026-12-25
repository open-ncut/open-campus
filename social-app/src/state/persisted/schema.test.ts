import {type DidString} from '@atproto/syntax'

import {logger} from '#/logger'
import {defaults, type Schema, tryParse, tryStringify} from './schema'

jest.mock('#/logger', () => ({
  logger: {
    error: jest.fn(),
  },
}))

const mockLoggerError = jest.mocked(logger.error)
const DID = 'did:plc:alice' as DidString

function makeState(): Schema {
  return {
    ...defaults,
    colorMode: 'dark',
    darkTheme: 'dark',
    accent: 'indigo',
    session: {
      accounts: [
        {
          service: 'https://bsky.social',
          did: DID,
          handle: 'alice.test',
          email: 'alice@example.com',
          emailConfirmed: true,
          emailAuthFactor: false,
          refreshJwt: 'refresh',
          accessJwt: 'access',
          signupQueued: false,
          active: true,
          status: 'active',
          pdsUrl: 'https://pds.example.com',
          isSelfHosted: true,
        },
      ],
      currentAccount: {
        did: DID,
        service: 'https://bsky.social',
        handle: 'alice.test',
      },
    },
    reminders: {lastEmailConfirm: '2026-01-01T00:00:00.000Z'},
    languagePrefs: {
      primaryLanguage: 'en',
      contentLanguages: ['en', 'ja'],
      postLanguage: 'en',
      postLanguageHistory: ['en', 'ja'],
      appLanguage: 'en',
    },
    requireAltTextEnabled: true,
    largeAltBadgeEnabled: true,
    externalEmbeds: {
      giphy: 'show',
      tenor: 'hide',
      klipy: 'show',
      youtube: 'show',
      youtubeShorts: 'hide',
      twitch: 'show',
      vimeo: 'hide',
      spotify: 'show',
      appleMusic: 'hide',
      soundcloud: 'show',
      flickr: 'hide',
      bandcamp: 'show',
      freemix: 'hide',
    },
    invites: {copiedInvites: ['INVITE']},
    onboarding: {step: 'Home'},
    hiddenPosts: ['post-1'],
    useInAppBrowser: true,
    lastSelectedHomeFeed: 'home',
    pdsAddressHistory: ['https://bsky.social'],
    disableHaptics: true,
    disableAutoplay: true,
    kawaii: true,
    hasCheckedForStarterPack: true,
    subtitlesEnabled: false,
    mutedThreads: ['muted'],
    trendingDisabled: true,
    trendingVideoDisabled: false,
  }
}

function latestIssues(): unknown {
  const meta = mockLoggerError.mock.calls.at(-1)?.[1] as
    | {errors?: unknown}
    | undefined
  return meta?.errors
}

beforeEach(() => {
  mockLoggerError.mockReset()
})

describe('persisted schema tryParse', () => {
  it('accepts defaults', () => {
    const raw = JSON.stringify(defaults)
    expect(tryParse(raw)).toEqual(JSON.parse(raw))
    expect(mockLoggerError).not.toHaveBeenCalled()
  })

  it('accepts a fully populated state', () => {
    const state = makeState()
    const raw = JSON.stringify(state)
    expect(tryParse(raw)).toEqual(JSON.parse(raw))
    expect(mockLoggerError).not.toHaveBeenCalled()
  })

  it('preserves unknown top-level and nested fields', () => {
    const raw = JSON.stringify({
      ...makeState(),
      unknownTopLevel: {enabled: true},
      session: {
        accounts: [
          {
            service: 'https://bsky.social',
            did: DID,
            handle: 'alice.test',
            unknownAccountField: 1,
          },
        ],
        unknownSessionField: 'keep',
      },
    })
    expect(tryParse(raw)).toEqual(JSON.parse(raw))
    expect(mockLoggerError).not.toHaveBeenCalled()
  })

  it('reports missing required top-level fields', () => {
    const state: Partial<Schema> = {...makeState()}
    delete state.colorMode
    expect(tryParse(JSON.stringify(state))).toBeUndefined()
    expect(mockLoggerError).toHaveBeenCalledWith(
      'persisted store: data failed validation on read',
      {
        errors: [
          {
            code: 'invalid_type',
            expected: "'system' | 'light' | 'dark'",
            path: 'colorMode',
          },
        ],
      },
    )
  })

  it('reports missing required nested fields', () => {
    const state = makeState()
    const languagePrefs: Partial<Schema['languagePrefs']> = {
      ...state.languagePrefs,
    }
    delete languagePrefs.primaryLanguage
    const broken = {...state, languagePrefs}

    expect(tryParse(JSON.stringify(broken))).toBeUndefined()
    expect(latestIssues()).toEqual([
      {
        code: 'invalid_type',
        expected: 'string',
        path: 'languagePrefs.primaryLanguage',
      },
    ])
  })

  it('rejects invalid enums, types, and array elements', () => {
    const raw = JSON.stringify({
      ...makeState(),
      colorMode: 'sepia',
      requireAltTextEnabled: 'yes',
      externalEmbeds: {giphy: 'maybe'},
      hiddenPosts: ['ok', 2],
    })

    expect(tryParse(raw)).toBeUndefined()
    expect(latestIssues()).toEqual([
      {
        code: 'invalid_value',
        expected: "'system' | 'light' | 'dark'",
        path: 'colorMode',
      },
      {
        code: 'invalid_type',
        expected: 'boolean',
        path: 'requireAltTextEnabled',
      },
      {
        code: 'invalid_value',
        expected: "'show' | 'hide'",
        path: 'externalEmbeds.giphy',
      },
      {
        code: 'invalid_type',
        expected: 'string',
        path: 'hiddenPosts.1',
      },
    ])
  })

  it('allows currentAccount without service and handle', () => {
    const state = makeState()
    state.session.currentAccount = {did: DID}
    const raw = JSON.stringify(state)

    expect(tryParse(raw)).toEqual(JSON.parse(raw))
    expect(mockLoggerError).not.toHaveBeenCalled()
  })

  it('rejects invalid optional currentAccount service and handle types', () => {
    const raw = JSON.stringify({
      ...makeState(),
      session: {
        accounts: [],
        currentAccount: {did: DID, service: 42, handle: false},
      },
    })

    expect(tryParse(raw)).toBeUndefined()
    expect(latestIssues()).toEqual([
      {
        code: 'invalid_type',
        expected: 'string',
        path: 'session.currentAccount.service',
      },
      {
        code: 'invalid_type',
        expected: 'string',
        path: 'session.currentAccount.handle',
      },
    ])
  })

  it('still requires service and handle on accounts', () => {
    const raw = JSON.stringify({
      ...makeState(),
      session: {
        accounts: [{did: DID}],
      },
    })

    expect(tryParse(raw)).toBeUndefined()
    expect(latestIssues()).toEqual([
      {
        code: 'invalid_type',
        expected: 'string',
        path: 'session.accounts.0.service',
      },
      {
        code: 'invalid_type',
        expected: 'string',
        path: 'session.accounts.0.handle',
      },
    ])
  })

  it('rejects malformed did values in accounts and currentAccount', () => {
    const raw = JSON.stringify({
      ...makeState(),
      session: {
        accounts: [
          {
            service: 'https://bsky.social',
            did: 'did:plc:',
            handle: 'alice.test',
          },
        ],
        currentAccount: {did: 'not-a-did'},
      },
    })

    expect(tryParse(raw)).toBeUndefined()
    expect(latestIssues()).toEqual([
      {
        code: 'custom',
        expected: 'DidString',
        path: 'session.accounts.0.did',
      },
      {
        code: 'custom',
        expected: 'DidString',
        path: 'session.currentAccount.did',
      },
    ])
  })

  it('rejects non-string did values as invalid type', () => {
    const raw = JSON.stringify({
      ...makeState(),
      session: {
        accounts: [{service: 'https://bsky.social', did: 123, handle: 'a.test'}],
      },
    })

    expect(tryParse(raw)).toBeUndefined()
    expect(latestIssues()).toEqual([
      {
        code: 'invalid_type',
        expected: 'string',
        path: 'session.accounts.0.did',
      },
    ])
  })

  it('rejects non-object roots', () => {
    expect(tryParse('[]')).toBeUndefined()
    expect(latestIssues()).toEqual([
      {code: 'invalid_type', expected: 'object', path: ''},
    ])
  })

  it('returns undefined and logs invalid JSON', () => {
    expect(tryParse('{')).toBeUndefined()
    expect(mockLoggerError).toHaveBeenCalledWith(
      'persisted state: failed to parse root state from storage',
      {message: expect.any(SyntaxError)},
    )
  })

  it.each(['null', '0', 'false', '""'])(
    'returns undefined for falsy JSON without validating: %s',
    raw => {
      expect(tryParse(raw)).toBeUndefined()
      expect(mockLoggerError).not.toHaveBeenCalled()
    },
  )
})

describe('persisted schema tryStringify', () => {
  it('serializes a valid state', () => {
    const state = makeState()
    expect(tryStringify(state)).toBe(JSON.stringify(state))
    expect(mockLoggerError).not.toHaveBeenCalled()
  })

  it('serializes defaults and preserves unknown fields', () => {
    expect(tryStringify(defaults)).toBe(JSON.stringify(defaults))

    const withUnknown = {...makeState(), extraField: 'kept'}
    expect(tryStringify(withUnknown)).toBe(JSON.stringify(withUnknown))
  })

  it('rejects invalid schemas before stringifying', () => {
    const invalid = {
      ...makeState(),
      colorMode: 'sepia',
    } as unknown as Schema

    expect(tryStringify(invalid)).toBeUndefined()
    expect(mockLoggerError).toHaveBeenCalledWith(
      'persisted state: failed stringifying root state',
      {message: expect.any(Error)},
    )
    const logged = mockLoggerError.mock.calls[0]?.[1] as
      | {message?: Error}
      | undefined
    expect(logged?.message?.name).toBe('SchemaValidationError')
    expect(logged?.message?.message).toContain('colorMode')
  })

  it('returns undefined and logs when JSON.stringify throws', () => {
    const value = makeState() as Schema & {self?: unknown}
    value.self = value

    expect(tryStringify(value)).toBeUndefined()
    expect(mockLoggerError).toHaveBeenCalledWith(
      'persisted state: failed stringifying root state',
      {message: expect.any(TypeError)},
    )
  })
})
