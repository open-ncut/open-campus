import {afterEach, beforeEach, expect, jest, test} from '@jest/globals'

import {type LinkResolvers, resolveLink} from '#/lib/api/resolve'
import {makeStarterPackLink} from '#/lib/routes/links'
import {getAppOrigin, toShareUrl} from '#/lib/strings/url-helpers'
import {
  main as appBskyFeedGetFeedGenerator,
} from '#/lexicons/app/bsky/feed/getFeedGenerator'
import {main as appBskyGraphGetList} from '#/lexicons/app/bsky/graph/getList'
import {
  main as appBskyGraphGetStarterPack,
} from '#/lexicons/app/bsky/graph/getStarterPack'

const mockCreateComposerImage = jest.fn()
const mockDownloadAndResize = jest.fn()
jest.mock('#/env', () => ({
  ...jest.requireActual<typeof import('#/env')>('#/env'),
  OPEN_CAMPUS_CLOSED: true,
}))
jest.mock('#/logger/sentry/lib', () => ({
  Sentry: {
    startInactiveSpan: jest.fn(),
    withActiveSpan: jest.fn(),
  },
}))
jest.mock('#/lib/media/manip', () => ({
  downloadAndResize: (...args: unknown[]) => mockDownloadAndResize(...args),
}))
jest.mock('#/state/gallery', () => ({
  createComposerImage: (...args: unknown[]) => mockCreateComposerImage(...args),
}))

const targetUrl = 'https://docs.example/article'

beforeEach(() => {
  jest.clearAllMocks()
  jest.spyOn(globalThis, 'fetch')
})

afterEach(() => {
  jest.restoreAllMocks()
})

test('external links are stored without fetching previews in closed mode', async () => {
  const result = await resolveLink({} as LinkResolvers, targetUrl)

  expect(fetch).not.toHaveBeenCalled()
  expect(mockDownloadAndResize).not.toHaveBeenCalled()
  expect(mockCreateComposerImage).not.toHaveBeenCalled()
  expect(result).toEqual({
    type: 'external',
    uri: targetUrl,
    title: '',
    description: '',
    thumb: undefined,
    authorDid: undefined,
    associatedRefs: undefined,
    view: undefined,
  })
})

test('direct image links are kept without thumbnail work', async () => {
  const imageUrl = 'https://images.example/photo.jpg'

  const result = await resolveLink({} as LinkResolvers, imageUrl)

  expect(fetch).not.toHaveBeenCalled()
  expect(mockDownloadAndResize).not.toHaveBeenCalled()
  expect(result).toMatchObject({
    type: 'external',
    uri: imageUrl,
    thumb: undefined,
  })
})

const did = 'did:plc:abcdefghijklmnopqrstuvwx'
const rkey = '3kbeuduu7m22v'

test.each([
  {
    kind: 'feed',
    url: toShareUrl(`/profile/${did}/feed/${rkey}`),
    collection: 'app.bsky.feed.generator',
    endpoint: appBskyFeedGetFeedGenerator,
    parameter: 'feed',
    responseKey: 'view',
  },
  {
    kind: 'list',
    url: toShareUrl(`/profile/${did}/lists/${rkey}`),
    collection: 'app.bsky.graph.list',
    endpoint: appBskyGraphGetList,
    parameter: 'list',
    responseKey: 'list',
  },
  {
    kind: 'starter-pack',
    url: makeStarterPackLink(did, rkey),
    collection: 'app.bsky.graph.starterpack',
    endpoint: appBskyGraphGetStarterPack,
    parameter: 'starterPack',
    responseKey: 'starterPack',
  },
])('resolves shared campus $kind links as records', async fixture => {
  const url = new URL(fixture.url)
  expect(url.origin).toBe(getAppOrigin())
  url.searchParams.set('ref_src', 'share')
  const uri = `at://${did}/${fixture.collection}/${rkey}`
  const view = {cid: 'test-cid', uri}
  const call = jest.fn(
    (_endpoint: unknown, _parameters: Record<string, string>) =>
      Promise.resolve({[fixture.responseKey]: view}),
  )
  const clients = {appviewClient: {call}} as unknown as LinkResolvers

  const result = await resolveLink(clients, url.href)

  expect(call).toHaveBeenCalledWith(fixture.endpoint, {
    [fixture.parameter]: uri,
  })
  expect(result).toEqual({
    type: 'record',
    record: view,
    kind: fixture.kind,
    view,
  })
  expect(fetch).not.toHaveBeenCalled()
})

test('a starter pack path on another origin stays an external link', async () => {
  const uri = `https://other.example/start/${did}/${rkey}`

  const result = await resolveLink({} as LinkResolvers, uri)

  expect(result).toMatchObject({type: 'external', uri})
  expect(fetch).not.toHaveBeenCalled()
})
