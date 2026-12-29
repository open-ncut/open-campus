import {buildStateObject} from '#/lib/routes/helpers'
import {LINKING} from '#/lib/routes/linking'
import {
  BSKY_APP_HOST,
  convertBskyAppUrlIfNeeded,
  getChatInviteCodeFromUrl,
  isExternalUrl,
  isTrustedUrl,
  linkRequiresWarning,
  postUrlToAtUri,
  toShareUrl,
} from '#/lib/strings/url-helpers'
import {router} from '#/routes'

jest.mock('#/env', () => ({
  ...jest.requireActual('#/env'),
  IS_NATIVE: true,
  OPEN_CAMPUS_CLOSED: true,
}))

it('accepts the campus origin and restores native search parameters', () => {
  const filters = {q: '图书馆', author: 'alice.campus.local', lang: 'zh'}
  const url = new URL('/search', BSKY_APP_HOST)
  url.search = new URLSearchParams(filters).toString()

  expect(LINKING.prefixes).toContain(url.origin)
  expect(LINKING.getStateFromPath(url.pathname + url.search)).toEqual(
    buildStateObject('SearchTab', 'Search', filters),
  )
})

it('routes short share links to the resolver screen', () => {
  expect(LINKING.getStateFromPath('/s/Ab12Cd34')).toEqual(
    buildStateObject('HomeTab', 'ShortLink', {cardId: 'Ab12Cd34'}, [
      {name: 'Home', params: {}},
    ]),
  )
})

it.each([
  ['/profile/alice.campus.local', 'Profile'],
  [
    '/profile/alice.campus.local/post/3kabc?share=sc_1&ref=a%2Fb#reply',
    'PostThread',
  ],
  ['/profile/did:web:campus.local/feed/discover?ref=copy', 'CustomFeed'],
  ['/s/Ab12Cd34', 'ShortLink'],
])('navigates to a shared campus link in-app: %s', (path, screen) => {
  const url = toShareUrl(path)
  const href = convertBskyAppUrlIfNeeded(url)

  // TextLink checks the original URL and useLink checks the converted href.
  expect(isExternalUrl(url)).toBe(false)
  expect(href).toBe(path)
  expect(isExternalUrl(href)).toBe(false)
  expect(router.matchPath(href)[0]).toBe(screen)
})

it('handles case-insensitive campus origins for in-app routes', () => {
  const upperOriginUrl = toShareUrl('/profile/alice.campus.local').replace(
    BSKY_APP_HOST,
    BSKY_APP_HOST.toUpperCase(),
  )
  expect(isExternalUrl(upperOriginUrl)).toBe(false)
  expect(convertBskyAppUrlIfNeeded(upperOriginUrl)).toBe(
    '/profile/alice.campus.local',
  )
})

it('leaves other origins, non-route campus paths, protocol-relative paths, and RSS URLs external', () => {
  const origin = BSKY_APP_HOST
  const otherHost = new URL('/profile/alice.test', origin)
  otherHost.hostname += '.example.org'
  const otherPort = new URL('/profile/alice.test/post/3kabc', origin)
  otherPort.port = otherPort.port === '8443' ? '9443' : '8443'
  const otherScheme = new URL('/profile/alice.test', origin)
  otherScheme.protocol = otherScheme.protocol === 'http:' ? 'https:' : 'http:'
  for (const url of [
    otherHost.href,
    otherPort.href,
    otherScheme.href,
    'https://example.org/profile/alice.test/feed/discover',
    `${origin}/blobs/bafy123`,
    `${origin}/xrpc/com.atproto.server.describeServer`,
    `${origin}/.well-known/did.json`,
    `${origin}/admin/ui`,
    `${origin}//example.org/profile/alice.test`,
  ]) {
    expect(convertBskyAppUrlIfNeeded(url)).toBe(url)
    expect(isExternalUrl(url)).toBe(true)
  }
  for (const url of [
    `${origin}/profile/alice.test/rss`,
    `${origin}/profile/alice.test/feed/rss`,
  ]) {
    expect(isExternalUrl(url)).toBe(true)
    expect(isExternalUrl(convertBskyAppUrlIfNeeded(url))).toBe(true)
  }
})

it('trusts and parses only the configured campus origin in closed mode', () => {
  const path = '/profile/alice.campus.local/post/3kabc'
  const postUri = 'at://alice.campus.local/app.bsky.feed.post/3kabc'

  expect(isTrustedUrl(`${BSKY_APP_HOST}/support/tos`)).toBe(true)
  expect(isTrustedUrl(`${BSKY_APP_HOST}.evil.org/support/tos`)).toBe(false)
  expect(isTrustedUrl('//evil.org/profile/alice.test')).toBe(false)
  expect(
    linkRequiresWarning(`${BSKY_APP_HOST}/support/tos`, 'Terms of Service'),
  ).toBe(false)

  expect(postUrlToAtUri(`${BSKY_APP_HOST}${path}`)).toBe(postUri)
  expect(postUrlToAtUri(`https://bsky.app${path}`)).toBeUndefined()

  expect(getChatInviteCodeFromUrl(`${BSKY_APP_HOST}/chat/abcdefghij`)).toBe(
    'abcdefghij',
  )
  expect(
    getChatInviteCodeFromUrl('https://bsky.app/chat/abcdefghij'),
  ).toBeUndefined()
})

it('repairs pre-fix share links that encoded the query into the rkey', () => {
  const path = '/profile/y.open.oak.md/post/3n3u7ser2ds25'
  const share = 'sc_7c699ffd8411474dbf7227a8c01047c8'
  const legacyPath = `${path}%3Fshare=${share}`
  const inAppHref = convertBskyAppUrlIfNeeded(toShareUrl(legacyPath))
  expect(inAppHref).toBe(legacyPath)
  expect(router.matchPath(inAppHref)).toEqual([
    'PostThread',
    {
      name: 'y.open.oak.md',
      rkey: '3n3u7ser2ds25',
      share,
    },
  ])
  expect(LINKING.getStateFromPath(legacyPath)).toEqual(
    buildStateObject(
      'HomeTab',
      'PostThread',
      {
        name: 'y.open.oak.md',
        rkey: '3n3u7ser2ds25',
        share,
      },
      [{name: 'Home', params: {}}],
    ),
  )
})

it('keeps /invite/scan routed to InviteScanner ahead of /invite/:code', () => {
  expect(LINKING.getStateFromPath('/invite/scan')).toEqual(
    buildStateObject('HomeTab', 'InviteScanner', {}, [
      {name: 'Home', params: {}},
    ]),
  )
  expect(LINKING.getStateFromPath('/invite/OC-7K9M-2P4Q-8R3T')).toEqual(
    buildStateObject('HomeTab', 'InviteLanding', {code: 'OC-7K9M-2P4Q-8R3T'}, [
      {name: 'Home', params: {}},
    ]),
  )
  expect(LINKING.getStateFromPath('/settings/invite-codes')).toEqual(
    buildStateObject('HomeTab', 'InviteCodes', {}, [
      {name: 'Home', params: {}},
    ]),
  )
})
