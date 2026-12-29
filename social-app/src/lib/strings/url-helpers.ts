import {type AtIdentifierString, AtUri, isValidRecordKey} from '@atproto/syntax'
import TLDs from 'tlds'

import {BSKY_SERVICE, getOpenCampusWebOrigin} from '#/lib/constants'
import {isInvalidHandle} from '#/lib/strings/handles'
import {startUriToStarterPackUri} from '#/lib/strings/starter-pack'
import {logger} from '#/logger'
import {OPEN_CAMPUS_CLOSED} from '#/env'

export const BSKY_APP_HOST = 'https://bsky.app'
export const BSKY_HOSTING_ENDSWITH = '.host.bsky.network'
const BSKY_TRUSTED_HOSTS = [
  'bsky\\.app',
  'bsky\\.social',
  'blueskyweb\\.xyz',
  'blueskyweb\\.zendesk\\.com',
  ...(__DEV__ ? ['localhost:19006', 'localhost:8100'] : []),
]

/*
 * This will allow any BSKY_TRUSTED_HOSTS value by itself or with a subdomain.
 * It will also allow relative paths like /profile as well as #.
 */
const TRUSTED_REGEX = new RegExp(
  `^(http(s)?://(([\\w-]+\\.)?${BSKY_TRUSTED_HOSTS.join(
    '|([\\w-]+\\.)?',
  )})|/|#)`,
)

export function canParseUrl(url: string | URL, base?: string | URL): boolean {
  try {
    new URL(url, base)
    return true
  } catch {
    return false
  }
}

export function isValidDomain(str: string): boolean {
  return !!TLDs.find(tld => {
    let i = str.lastIndexOf(tld)
    if (i === -1) {
      return false
    }
    return str.charAt(i - 1) === '.' && i === str.length - tld.length
  })
}

export function makeRecordUri(
  didOrName: string,
  collection: string,
  rkey: string,
) {
  const urip = new AtUri('at://placeholder.placeholder/')
  // the helper takes the did or handle as a plain string
  urip.host = didOrName as AtIdentifierString
  urip.collection = collection
  urip.rkey = rkey
  return urip.toString()
}

export function toNiceDomain(url: string): string {
  try {
    const urlp = new URL(url)
    if (`https://${urlp.host}` === BSKY_SERVICE) {
      return 'Bluesky Social'
    }
    return urlp.host ? urlp.host : url
  } catch (e) {
    return url
  }
}

export function toShortUrl(url: string): string {
  try {
    const urlp = new URL(url)
    if (urlp.protocol !== 'http:' && urlp.protocol !== 'https:') {
      return url
    }
    const path =
      (urlp.pathname === '/' ? '' : urlp.pathname) + urlp.search + urlp.hash
    if (path.length > 15) {
      return urlp.host + path.slice(0, 13) + '...'
    }
    return urlp.host + path
  } catch (e) {
    return url
  }
}

export function toShareUrl(url: string): string {
  if (!/^https?:\/\//.test(url)) {
    /*
     * Resolve against the app origin so a query string stays a query string.
     * Assigning the whole value to `pathname` would percent-encode `?` and
     * `#`, turning `/post/abc?share=sc_1` into `/post/abc%3Fshare=sc_1`.
     */
    url = new URL(url, getAppOrigin()).toString()
  }
  return url
}

export function toBskyAppUrl(url: string): string {
  return new URL(url, BSKY_APP_HOST).toString()
}

export function toNiceHostingUrl(url: string): string {
  try {
    const urlp = new URL(url)
    if (urlp.host.endsWith(BSKY_HOSTING_ENDSWITH)) {
      return 'Bluesky'
    }
    return urlp.host
  } catch {
    return url
  }
}

/**
 * Whether the given service URL points at a Bluesky-operated PDS. True when the
 * host is `bsky.social` (the {@link BSKY_SERVICE} host) or ends with
 * `.host.bsky.network`. Returns false if the URL can't be parsed.
 */
export function isBlueskyHostedUrl(url: string): boolean {
  try {
    const {host} = new URL(url)
    return (
      host === new URL(BSKY_SERVICE).host ||
      host.endsWith(BSKY_HOSTING_ENDSWITH)
    )
  } catch {
    return false
  }
}

export function isBskyAppUrl(url: string): boolean {
  return url.startsWith('https://bsky.app/')
}

export function isRelativeUrl(url: string): boolean {
  return /^\/[^/]/.test(url)
}

export function isBskyRSSUrl(url: string): boolean {
  return (
    (url.startsWith('https://bsky.app/') || isRelativeUrl(url)) &&
    /\/rss\/?$/.test(url)
  )
}

/** Older share cards encoded the query separator into the post's record key. */
export function repairLegacySharePath(path: string): string {
  return path.replace(/%3F(share=)/gi, '?$1')
}

/** Only convert shared content. The same origin also serves files and entry points. */
function getCampusContentPath(url: string): string | undefined {
  if (!OPEN_CAMPUS_CLOSED || !/^https?:\/\//i.test(url)) return

  let parsed: URL
  try {
    parsed = new URL(url)
  } catch {
    return
  }
  if (parsed.origin !== getAppOrigin()) return
  const {pathname, search, hash} = parsed
  if (
    /^\/profile\/[^/]+(?:\/(?:post|feed)\/[^/]+)?$/i.test(pathname) ||
    /^\/s\/[^/]+$/.test(pathname)
  ) {
    const href = repairLegacySharePath(pathname) + search + hash
    // useOpenLink resolves relative RSS links against the upstream host.
    if (!isBskyRSSUrl(href)) return href
  }
}

export function isExternalUrl(url: string): boolean {
  return (
    isBskyRSSUrl(url) ||
    (url.startsWith('http') && !isBskyAppUrl(url) && !getCampusContentPath(url))
  )
}

export function isTrustedUrl(url: string): boolean {
  return TRUSTED_REGEX.test(url)
}

export function isBskyPostUrl(url: string): boolean {
  return postUrlToAtUri(url) !== undefined
}

function appRecordPathname(url: string): string {
  try {
    const parsed = new URL(url)
    if (
      (parsed.protocol === 'http:' || parsed.protocol === 'https:') &&
      (parsed.origin === BSKY_APP_HOST ||
        (OPEN_CAMPUS_CLOSED && parsed.origin === getAppOrigin()))
    ) {
      return parsed.pathname
    }
  } catch {}
  return ''
}

export function postUrlToAtUri(url: string): string | undefined {
  const match = /^\/profile\/([^/]+)\/post\/([^/]+)/i.exec(
    appRecordPathname(url),
  )
  if (match && isValidRecordKey(match[2])) {
    return parsePostAtUri(`at://${match[1]}/app.bsky.feed.post/${match[2]}`)
  }
}

export function isBskyCustomFeedUrl(url: string): boolean {
  return /^\/profile\/[^/]+\/feed\/[^/]+/i.test(appRecordPathname(url))
}

export function isBskyListUrl(url: string): boolean {
  return /^\/profile\/[^/]+\/lists\/[^/]+/i.test(appRecordPathname(url))
}

export function isBskyStartUrl(url: string): boolean {
  return /^\/start\/[^/]+\/[^/]+/i.test(appRecordPathname(url))
}

export function isBskyStarterPackUrl(url: string): boolean {
  return /^\/starter-pack\/[^/]+\/[^/]+/i.test(appRecordPathname(url))
}

// Invite codes are 7 alphanumeric characters long, supporting up to 10 here to future-proof.
export const CHAT_INVITE_CODE_REGEX = /^\/chat\/([a-zA-Z0-9]{7,10})$/

export function getAppOrigin(): string {
  return OPEN_CAMPUS_CLOSED ? getOpenCampusWebOrigin() : BSKY_APP_HOST
}

export function toChatInviteUrl(code: string): string {
  return new URL(`/chat/${code}`, getAppOrigin()).toString()
}

export function getChatInviteCodeFromUrl(url: string): string | undefined {
  if (!isRelativeUrl(url) && !/^https?:\/\//.test(url)) return undefined
  try {
    const origin = getAppOrigin()
    const parsed = new URL(url, origin)
    if (parsed.origin !== origin && parsed.origin !== BSKY_APP_HOST) {
      return undefined
    }
    return parsed.pathname.match(CHAT_INVITE_CODE_REGEX)?.[1]
  } catch {
    return undefined
  }
}

export function isBskyChatInviteUrl(url: string): boolean {
  return getChatInviteCodeFromUrl(url) !== undefined
}

export function isBskyDownloadUrl(url: string): boolean {
  if (isExternalUrl(url)) {
    return false
  }
  return url === '/download' || url.startsWith('/download?')
}

export function convertBskyAppUrlIfNeeded(url: string): string {
  if (isBskyAppUrl(url)) {
    try {
      const urlp = new URL(url)

      if (isBskyStartUrl(url)) {
        return startUriToStarterPackUri(urlp.pathname)
      }

      return urlp.pathname + urlp.search
    } catch (e) {
      console.error('Unexpected error in convertBskyAppUrlIfNeeded()', e)
    }
  } else if (isShortLink(url)) {
    // We only want to do this on native, web handles the 301 for us
    return shortLinkToHref(url)
  }
  return getCampusContentPath(url) ?? url
}

export function listUriToHref(url: string): string {
  try {
    const {hostname, rkey} = new AtUri(url)
    return `/profile/${hostname}/lists/${rkey}`
  } catch {
    return ''
  }
}

export function feedUriToHref(url: string): string {
  try {
    const {hostname, rkey} = new AtUri(url)
    return `/profile/${hostname}/feed/${rkey}`
  } catch {
    return ''
  }
}

/**
 * Returns the at-uri when it points to a post, otherwise undefined. For
 * untrusted input like link params.
 */
export function parsePostAtUri(
  uri: string | null | undefined,
): string | undefined {
  if (!uri) return
  try {
    const urip = new AtUri(uri)
    if (urip.collection !== 'app.bsky.feed.post' || !urip.rkey) return
    return urip.toString()
  } catch {
    return
  }
}

export function postUriToRelativePath(
  uri: string,
  options?: {handle?: string},
): string | undefined {
  try {
    const {hostname, rkey} = new AtUri(uri)
    const handleOrDid =
      options?.handle && !isInvalidHandle(options.handle)
        ? options.handle
        : hostname
    return `/profile/${handleOrDid}/post/${rkey}`
  } catch {
    return undefined
  }
}

/**
 * Checks if the label in the post text matches the host of the link facet.
 *
 * Hosts are case-insensitive, so should be lowercase for comparison.
 * @see https://www.rfc-editor.org/rfc/rfc3986#section-3.2.2
 */
export function linkRequiresWarning(uri: string, label: string) {
  const labelDomain = labelToDomain(label)

  // We should trust any relative URL or a # since we know it links to internal content
  if (isRelativeUrl(uri) || uri === '#') {
    return false
  }

  let urip
  try {
    urip = new URL(uri)
  } catch {
    return true
  }

  const host = urip.hostname.toLowerCase()
  if (isTrustedUrl(uri)) {
    // if this is a link to internal content, warn if it represents itself as a URL to another app
    return !!labelDomain && labelDomain !== host && isPossiblyAUrl(labelDomain)
  } else {
    // if this is a link to external content, warn if the label doesnt match the target
    if (!labelDomain) {
      return true
    }
    return labelDomain !== host
  }
}

/**
 * Returns a lowercase domain hostname if the label is a valid URL.
 *
 * Hosts are case-insensitive, so should be lowercase for comparison.
 * @see https://www.rfc-editor.org/rfc/rfc3986#section-3.2.2
 */
export function labelToDomain(label: string): string | undefined {
  // any spaces just immediately consider the label a non-url
  if (/\s/.test(label)) {
    return undefined
  }
  try {
    return new URL(label).hostname.toLowerCase()
  } catch {}
  try {
    return new URL('https://' + label).hostname.toLowerCase()
  } catch {}
  return undefined
}

export function isPossiblyAUrl(str: string): boolean {
  str = str.trim()
  if (str.startsWith('http://')) {
    return true
  }
  if (str.startsWith('https://')) {
    return true
  }
  const [firstWord] = str.split(/[\s\/]/)
  return isValidDomain(firstWord)
}

const TLD_SET = new Set(TLDs)
const MULTI_PART_SUFFIXES = new Set([
  'co.uk',
  'org.uk',
  'ac.uk',
  'gov.uk',
  'com.cn',
  'edu.cn',
  'gov.cn',
  'org.cn',
  'net.cn',
  'com.hk',
  'edu.hk',
  'com.tw',
  'edu.tw',
  'org.tw',
  'co.jp',
  'ne.jp',
  'or.jp',
  'ac.jp',
  'co.kr',
  'or.kr',
  'com.au',
  'edu.au',
  'com.br',
  'com.sg',
  'edu.sg',
])

export function splitApexDomain(hostname: string): [string, string] {
  const normalized = hostname.trim().toLowerCase()
  const labels = normalized.split('.').filter(Boolean)
  if (labels.length < 2) {
    return ['', hostname]
  }
  const tld = labels[labels.length - 1]
  if (!TLD_SET.has(tld)) {
    return ['', hostname]
  }
  const lastTwo = `${labels[labels.length - 2]}.${tld}`
  const suffixLen =
    labels.length >= 3 && MULTI_PART_SUFFIXES.has(lastTwo) ? 2 : 1
  const apexStart = labels.length - (suffixLen + 1)
  if (apexStart <= 0) {
    return ['', hostname]
  }
  const origLabels = hostname.split('.')
  return [
    `${origLabels.slice(0, apexStart).join('.')}.`,
    origLabels.slice(apexStart).join('.'),
  ]
}

export function createBskyAppAbsoluteUrl(path: string): string {
  const sanitizedPath = path.replace(BSKY_APP_HOST, '').replace(/^\/+/, '')
  return `${BSKY_APP_HOST.replace(/\/$/, '')}/${sanitizedPath}`
}

/**
 * Wraps an external URL in the go.bsky.app redirect, which applies Bluesky's
 * link moderation. Closed mode skips it: the redirect service is a third-party
 * request, and in a network that can't reach it every link tap would hang.
 */
export function createProxiedUrl(url: string): string {
  if (OPEN_CAMPUS_CLOSED) return url

  let u
  try {
    u = new URL(url)
  } catch {
    return url
  }

  if (u?.protocol !== 'http:' && u?.protocol !== 'https:') {
    return url
  }

  return `https://go.bsky.app/redirect?u=${encodeURIComponent(url)}`
}

export function isShortLink(url: string): boolean {
  return url.startsWith('https://go.bsky.app/')
}

export function shortLinkToHref(url: string): string {
  try {
    const urlp = new URL(url)

    // For now we only support Starter Packs, but in the future we should add additional paths to this check
    const parts = urlp.pathname.split('/').filter(Boolean)
    if (parts.length === 1) {
      return `/starter-pack-short/${parts[0]}`
    }
    return url
  } catch (e) {
    logger.error('Failed to parse possible short link', {safeMessage: e})
    return url
  }
}

export function getHostnameFromUrl(url: string | URL): string | null {
  let urlp
  try {
    urlp = new URL(url)
  } catch (e) {
    return null
  }
  return urlp.hostname
}

export function getServiceAuthAudFromUrl(url: string | URL): string | null {
  const hostname = getHostnameFromUrl(url)
  if (!hostname) {
    return null
  }
  return `did:web:${hostname}`
}

// passes URL.parse, and has a TLD etc
export function definitelyUrl(maybeUrl: string) {
  try {
    if (maybeUrl.endsWith('.')) return null

    // Prepend 'https://' if the input doesn't start with a protocol
    if (!maybeUrl.startsWith('https://') && !maybeUrl.startsWith('http://')) {
      maybeUrl = 'https://' + maybeUrl
    }

    const url = new URL(maybeUrl)

    // Extract the hostname and split it into labels
    const hostname = url.hostname
    const labels = hostname.split('.')

    // Ensure there are at least two labels (e.g., 'example' and 'com')
    if (labels.length < 2) return null

    const tld = labels[labels.length - 1]

    // Check that the TLD is at least two characters long and contains only letters
    if (!/^[a-z]{2,}$/i.test(tld)) return null

    return url.toString()
  } catch {
    return null
  }
}
