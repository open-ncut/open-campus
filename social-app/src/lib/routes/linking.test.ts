import {buildStateObject} from '#/lib/routes/helpers'
import {LINKING} from '#/lib/routes/linking'
import {
  convertBskyAppUrlIfNeeded,
  getAppOrigin,
  isExternalUrl,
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
  const url = new URL('/search', getAppOrigin())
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
  ['/profile/alice.campus.local/post/3kabc?share=sc_1&ref=a%2Fb', 'PostThread'],
  ['/profile/did:web:campus.local/feed/discover?ref=copy#top', 'CustomFeed'],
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

it('leaves other origins and non-content campus URLs alone', () => {
  const origin = getAppOrigin()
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
    `${origin}/profile/alice.test/rss`,
    `${origin}/profile/alice.test/feed/rss`,
    `${origin}/invite/OC-7K9M-2P4Q-8R3T`,
    `${origin}/invite/scan`,
    `${origin}/chat/abcdefg`,
    `${origin}/blobs/photo`,
    `${origin}//example.org/profile/alice.test`,
  ]) {
    expect(convertBskyAppUrlIfNeeded(url)).toBe(url)
    expect(isExternalUrl(url)).toBe(true)
  }
})

it('repairs pre-fix share links that encoded the query into the rkey', () => {
  const path = '/profile/y.open.oak.md/post/3n3u7ser2ds25'
  const share = 'sc_7c699ffd8411474dbf7227a8c01047c8'
  const legacyPath = `${path}%3Fshare=${share}`
  expect(convertBskyAppUrlIfNeeded(toShareUrl(legacyPath))).toBe(
    `${path}?share=${share}`,
  )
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
