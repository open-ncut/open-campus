import {isDidString} from '@atproto/lex'
import {type DidString} from '@atproto/syntax'
import {PlatformInfo} from '@bsky.app/expo-bluesky-swiss-army'

import {deviceLanguageCodes, deviceLocales} from '#/locale/deviceLocales'
import {findSupportedAppLanguage} from '#/locale/helpers'
import {logger} from '#/logger'
import {ACCENT_IDS} from '#/alf/accentPresets'

const externalEmbedOptions = ['show', 'hide'] as const
type ExternalEmbedOption = (typeof externalEmbedOptions)[number]

/**
 * A account persisted to storage. Stored in the `accounts[]` array. Contains
 * base account info and access tokens.
 */
export type PersistedAccount = {
  service: string
  /**
   * Genuinely validated, not just branded: the validator rejects malformed
   * values at runtime and narrows the type to `DidString`.
   *
   * Weigh any further tightening of this field carefully. One failing field
   * fails the whole root schema, and {@link tryParse} then discards the ENTIRE
   * persisted state - every account and every preference - so the app boots
   * logged out with defaults. Persisted dids come from com.atproto.server
   * responses and are always canonical, so this particular check is safe.
   */
  did: DidString
  handle: string
  email?: string
  emailConfirmed?: boolean
  emailAuthFactor?: boolean
  refreshJwt?: string // optional because it can expire
  accessJwt?: string // optional because it can expire
  signupQueued?: boolean
  active?: boolean // optional for backwards compat
  /**
   * Known values: takendown, suspended, deactivated
   * @see https://github.com/bluesky-social/atproto/blob/5441fbde9ed3b22463e91481ec80cb095643e141/lexicons/com/atproto/server/getSession.json
   */
  status?: string
  pdsUrl?: string
  isSelfHosted?: boolean
}

/**
 * The current account. Stored in the `currentAccount` field.
 *
 * In previous versions, this included tokens and other info. Now, it's used
 * only to reference the `did` field, and all other fields are marked as
 * optional. They should be considered deprecated and not used, but are kept
 * here for backwards compat.
 */
export type PersistedCurrentAccount = Omit<
  PersistedAccount,
  'service' | 'handle'
> & {
  service?: string
  handle?: string
}

export type Schema = {
  colorMode: 'system' | 'light' | 'dark'
  darkTheme?: 'dim' | 'dark'
  accent?: (typeof ACCENT_IDS)[number]
  session: {
    accounts: PersistedAccount[]
    currentAccount?: PersistedCurrentAccount
  }
  reminders: {
    lastEmailConfirm?: string
  }
  languagePrefs: {
    /**
     * The target language for translating posts.
     *
     * BCP-47 2-letter language code without region.
     */
    primaryLanguage: string
    /**
     * The languages the user can read, passed to feeds.
     *
     * BCP-47 2-letter language codes without region.
     */
    contentLanguages: string[]
    /**
     * The language(s) the user is currently posting in, configured within the
     * composer. Multiple languages are separated by commas.
     *
     * BCP-47 2-letter language code without region.
     */
    postLanguage: string
    /**
     * The user's post language history, used to pre-populate the post language
     * selector in the composer. Within each value, multiple languages are separated
     * by commas.
     *
     * BCP-47 2-letter language codes without region.
     */
    postLanguageHistory: string[]
    /**
     * The language for UI translations in the app.
     *
     * BCP-47 2-letter language code with or without region,
     * to match with {@link AppLanguage}.
     */
    appLanguage: string
  }
  requireAltTextEnabled: boolean // should move to server
  largeAltBadgeEnabled?: boolean
  externalEmbeds?: {
    giphy?: ExternalEmbedOption
    tenor?: ExternalEmbedOption
    klipy?: ExternalEmbedOption
    youtube?: ExternalEmbedOption
    youtubeShorts?: ExternalEmbedOption
    twitch?: ExternalEmbedOption
    vimeo?: ExternalEmbedOption
    spotify?: ExternalEmbedOption
    appleMusic?: ExternalEmbedOption
    soundcloud?: ExternalEmbedOption
    flickr?: ExternalEmbedOption
    bandcamp?: ExternalEmbedOption
    freemix?: ExternalEmbedOption
  }
  invites: {
    copiedInvites: string[]
  }
  onboarding: {
    step: string
  }
  hiddenPosts?: string[] // should move to server
  useInAppBrowser?: boolean
  /** @deprecated */
  lastSelectedHomeFeed?: string
  pdsAddressHistory?: string[]
  disableHaptics?: boolean
  disableAutoplay?: boolean
  kawaii?: boolean
  hasCheckedForStarterPack?: boolean
  subtitlesEnabled?: boolean
  /** @deprecated */
  mutedThreads: string[]
  trendingDisabled?: boolean
  trendingVideoDisabled?: boolean
}

type ValidationIssue = {
  code: 'invalid_type' | 'invalid_value' | 'custom'
  expected?: string
  path: string
}

type Validator = (
  value: unknown,
  path: string,
  issues: ValidationIssue[],
) => boolean

function joinPath(path: string, key: string | number): string {
  return path ? `${path}.${key}` : String(key)
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function invalidType(
  issues: ValidationIssue[],
  path: string,
  expected: string,
): false {
  issues.push({code: 'invalid_type', expected, path})
  return false
}

const string: Validator = (value, path, issues) => {
  if (typeof value !== 'string') {
    return invalidType(issues, path, 'string')
  }
  return true
}

const boolean: Validator = (value, path, issues) => {
  if (typeof value !== 'boolean') {
    return invalidType(issues, path, 'boolean')
  }
  return true
}

const didString: Validator = (value, path, issues) => {
  if (typeof value !== 'string') {
    return invalidType(issues, path, 'string')
  }
  if (!isDidString(value)) {
    issues.push({code: 'custom', expected: 'DidString', path})
    return false
  }
  return true
}

function enumValidator(allowed: readonly string[]): Validator {
  const expected = allowed.map(value => `'${value}'`).join(' | ')
  return (value, path, issues) => {
    if (typeof value !== 'string') {
      return invalidType(issues, path, expected)
    }
    if (!allowed.includes(value)) {
      issues.push({code: 'invalid_value', expected, path})
      return false
    }
    return true
  }
}

function arrayOf(item: Validator): Validator {
  return (value, path, issues) => {
    if (!Array.isArray(value)) {
      return invalidType(issues, path, 'array')
    }
    const start = issues.length
    for (let i = 0; i < value.length; i++) {
      item(value[i], joinPath(path, i), issues)
    }
    return issues.length === start
  }
}

function optional(validator: Validator): Validator {
  return (value, path, issues) => {
    if (value === undefined) {
      return true
    }
    return validator(value, path, issues)
  }
}

function objectOf(fields: Readonly<Record<string, Validator>>): Validator {
  return (value, path, issues) => {
    if (!isRecord(value)) {
      return invalidType(issues, path, 'object')
    }
    const start = issues.length
    for (const [key, validator] of Object.entries(fields)) {
      validator(value[key], joinPath(path, key), issues)
    }
    return issues.length === start
  }
}

const optionalString = optional(string)
const optionalBoolean = optional(boolean)
const stringArray = arrayOf(string)
const optionalStringArray = optional(stringArray)

const accountFields: Record<string, Validator> = {
  service: string,
  did: didString,
  handle: string,
  email: optionalString,
  emailConfirmed: optionalBoolean,
  emailAuthFactor: optionalBoolean,
  refreshJwt: optionalString,
  accessJwt: optionalString,
  signupQueued: optionalBoolean,
  active: optionalBoolean,
  status: optionalString,
  pdsUrl: optionalString,
  isSelfHosted: optionalBoolean,
}
const accountValidator = objectOf(accountFields)
const currentAccountValidator = objectOf({
  ...accountFields,
  service: optionalString,
  handle: optionalString,
})

const externalEmbedOptionValidator = enumValidator(externalEmbedOptions)
const optionalExternalEmbedOption = optional(externalEmbedOptionValidator)
const externalEmbedsValidator = objectOf({
  giphy: optionalExternalEmbedOption,
  tenor: optionalExternalEmbedOption,
  klipy: optionalExternalEmbedOption,
  youtube: optionalExternalEmbedOption,
  youtubeShorts: optionalExternalEmbedOption,
  twitch: optionalExternalEmbedOption,
  vimeo: optionalExternalEmbedOption,
  spotify: optionalExternalEmbedOption,
  appleMusic: optionalExternalEmbedOption,
  soundcloud: optionalExternalEmbedOption,
  flickr: optionalExternalEmbedOption,
  bandcamp: optionalExternalEmbedOption,
  freemix: optionalExternalEmbedOption,
})

const sessionValidator = objectOf({
  accounts: arrayOf(accountValidator),
  currentAccount: optional(currentAccountValidator),
})

const remindersValidator = objectOf({
  lastEmailConfirm: optionalString,
})

const languagePrefsValidator = objectOf({
  primaryLanguage: string,
  contentLanguages: stringArray,
  postLanguage: string,
  postLanguageHistory: stringArray,
  appLanguage: string,
})

const invitesValidator = objectOf({
  copiedInvites: stringArray,
})

const onboardingValidator = objectOf({
  step: string,
})

const schemaValidator = objectOf({
  colorMode: enumValidator(['system', 'light', 'dark']),
  darkTheme: optional(enumValidator(['dim', 'dark'])),
  accent: optional(enumValidator(ACCENT_IDS)),
  session: sessionValidator,
  reminders: remindersValidator,
  languagePrefs: languagePrefsValidator,
  requireAltTextEnabled: boolean,
  largeAltBadgeEnabled: optionalBoolean,
  externalEmbeds: optional(externalEmbedsValidator),
  invites: invitesValidator,
  onboarding: onboardingValidator,
  hiddenPosts: optionalStringArray,
  useInAppBrowser: optionalBoolean,
  lastSelectedHomeFeed: optionalString,
  pdsAddressHistory: optionalStringArray,
  disableHaptics: optionalBoolean,
  disableAutoplay: optionalBoolean,
  kawaii: optionalBoolean,
  hasCheckedForStarterPack: optionalBoolean,
  subtitlesEnabled: optionalBoolean,
  mutedThreads: stringArray,
  trendingDisabled: optionalBoolean,
  trendingVideoDisabled: optionalBoolean,
})

class SchemaValidationError extends Error {
  issues: ValidationIssue[]

  constructor(issues: ValidationIssue[]) {
    super(
      `Invalid persisted state: ${issues
        .map(issue => `${issue.path || '<root>'}: ${issue.expected ?? issue.code}`)
        .join(', ')}`,
    )
    this.name = 'SchemaValidationError'
    this.issues = issues
  }
}

export const defaults: Schema = {
  colorMode: 'system',
  darkTheme: 'dim',
  accent: 'blue',
  session: {
    accounts: [],
    currentAccount: undefined,
  },
  reminders: {
    lastEmailConfirm: undefined,
  },
  languagePrefs: {
    primaryLanguage: deviceLanguageCodes[0] || 'en',
    contentLanguages: deviceLanguageCodes || [],
    postLanguage: deviceLanguageCodes[0] || 'en',
    postLanguageHistory: (deviceLanguageCodes || [])
      .concat(['en', 'ja', 'pt', 'de'])
      .slice(0, 6),
    // try full language tag first, then fallback to language code
    appLanguage: findSupportedAppLanguage([
      deviceLocales.at(0)?.languageTag,
      deviceLanguageCodes[0],
    ]),
  },
  requireAltTextEnabled: false,
  largeAltBadgeEnabled: false,
  externalEmbeds: {},
  mutedThreads: [],
  invites: {
    copiedInvites: [],
  },
  onboarding: {
    step: 'Home',
  },
  hiddenPosts: [],
  useInAppBrowser: undefined,
  lastSelectedHomeFeed: undefined,
  pdsAddressHistory: [],
  disableHaptics: false,
  disableAutoplay: PlatformInfo.getIsReducedMotionEnabled(),
  kawaii: false,
  hasCheckedForStarterPack: false,
  subtitlesEnabled: true,
  trendingDisabled: false,
  trendingVideoDisabled: false,
}

export function tryParse(rawData: string): Schema | undefined {
  let objData: unknown
  try {
    objData = JSON.parse(rawData)
  } catch (e) {
    logger.error('persisted state: failed to parse root state from storage', {
      message: e,
    })
  }
  if (!objData) {
    return undefined
  }
  const issues: ValidationIssue[] = []
  if (schemaValidator(objData, '', issues)) {
    return objData as Schema
  }
  const errors = issues.map(issue => ({
    code: issue.code,
    expected: issue.expected,
    path: issue.path,
  }))
  logger.error(`persisted store: data failed validation on read`, {errors})
  return undefined
}

export function tryStringify(value: Schema): string | undefined {
  try {
    const issues: ValidationIssue[] = []
    if (!schemaValidator(value, '', issues)) {
      throw new SchemaValidationError(issues)
    }
    return JSON.stringify(value)
  } catch (e) {
    logger.error(`persisted state: failed stringifying root state`, {
      message: e,
    })
    return undefined
  }
}
