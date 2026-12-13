import {type app} from '#/lexicons'
import {
  getPostImages,
  getPostShareUrl,
  getShareCardContentMaxHeight,
  SHARE_CARD_MAX_HEIGHT,
} from './helpers'

jest.mock('#/lib/strings/url-helpers', () => ({
  toShareUrl: (path: string) => `https://campus.example${path}`,
}))

const LOCAL_IMAGE = 'https://img.xiaoyuancat.com/feed/local.jpg'
const REMOTE_IMAGE = 'https://remote.example/feed/remote.jpg'

function makePost({
  uri = 'at://did:plc:alice/app.bsky.feed.post/3kabc',
  author = {},
  record = {},
  embed,
}: {
  uri?: string
  author?: Record<string, unknown>
  record?: Record<string, unknown>
  embed?: unknown
} = {}): app.bsky.feed.defs.PostView {
  return {
    uri,
    cid: 'bafyfake',
    author: {
      did: 'did:plc:alice',
      handle: 'alice.campus',
      ...author,
    },
    record: {
      $type: 'app.bsky.feed.post',
      text: '',
      createdAt: '2026-01-02T03:04:05.000Z',
      ...record,
    },
    indexedAt: '2026-01-02T03:04:05.000Z',
    embed,
  } as unknown as app.bsky.feed.defs.PostView
}

describe('getPostShareUrl', () => {
  it('builds the public post URL with the share parameter', () => {
    expect(getPostShareUrl(makePost())).toBe(
      'https://campus.example/profile/alice.campus/post/3kabc?share=demo',
    )
  })
})

describe('getPostImages', () => {
  it('reads an images#view embed and skips remote URLs', () => {
    const post = makePost({
      embed: {
        $type: 'app.bsky.embed.images#view',
        images: [
          {
            thumb: LOCAL_IMAGE,
            fullsize: LOCAL_IMAGE,
            alt: 'local',
            aspectRatio: {width: 4, height: 3},
          },
          {
            thumb: REMOTE_IMAGE,
            fullsize: REMOTE_IMAGE,
            alt: 'remote',
          },
        ],
      },
    })

    expect(getPostImages(post)).toEqual([
      {url: LOCAL_IMAGE, alt: 'local', aspectRatio: 4 / 3},
    ])
  })

  it('reads a gallery#view embed', () => {
    const post = makePost({
      embed: {
        $type: 'app.bsky.embed.gallery#view',
        items: [
          {
            $type: 'app.bsky.embed.gallery#viewImage',
            thumbnail: LOCAL_IMAGE,
            fullsize: LOCAL_IMAGE,
            alt: 'gallery',
            aspectRatio: {width: 1, height: 1},
          },
          {
            $type: 'app.bsky.embed.gallery#viewImage',
            thumbnail: REMOTE_IMAGE,
            fullsize: REMOTE_IMAGE,
            alt: 'remote',
            aspectRatio: {width: 1, height: 1},
          },
        ],
      },
    })

    expect(getPostImages(post)).toEqual([
      {url: LOCAL_IMAGE, alt: 'gallery', aspectRatio: 1},
    ])
  })

  it('reads the media half of a recordWithMedia view', () => {
    const post = makePost({
      embed: {
        $type: 'app.bsky.embed.recordWithMedia#view',
        record: {
          $type: 'app.bsky.embed.record#view',
          record: {},
        },
        media: {
          $type: 'app.bsky.embed.images#view',
          images: [
            {
              thumb: LOCAL_IMAGE,
              fullsize: LOCAL_IMAGE,
              alt: 'quoted media',
            },
          ],
        },
      },
    })

    expect(getPostImages(post)).toEqual([
      {url: LOCAL_IMAGE, alt: 'quoted media', aspectRatio: undefined},
    ])
  })

  it('returns no images when every URL is remote', () => {
    const post = makePost({
      embed: {
        $type: 'app.bsky.embed.images#view',
        images: [
          {
            thumb: REMOTE_IMAGE,
            fullsize: REMOTE_IMAGE,
            alt: 'remote',
          },
        ],
      },
    })

    expect(getPostImages(post)).toEqual([])
  })
})

describe('getShareCardContentMaxHeight', () => {
  it('reserves card padding, the footer, and the gap above it', () => {
    expect(
      getShareCardContentMaxHeight({
        cardPadding: 32,
        footerHeight: 221,
        footerMarginTop: 24,
      }),
    ).toBe(SHARE_CARD_MAX_HEIGHT - 32 * 2 - 221 - 24)
  })

  it('never returns a negative height', () => {
    expect(
      getShareCardContentMaxHeight({
        cardPadding: 32,
        footerHeight: SHARE_CARD_MAX_HEIGHT,
        footerMarginTop: 24,
      }),
    ).toBe(0)
  })
})
