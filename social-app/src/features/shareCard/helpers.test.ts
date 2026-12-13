import {type app} from '#/lexicons'
import {
  getPostCreatedAt,
  getPostImages,
  getPostShareUrl,
  getPostSourceLabel,
  getPostText,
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
  labels,
  indexedAt = '2026-01-02T03:04:05.000Z',
}: {
  uri?: string
  author?: Record<string, unknown>
  record?: Record<string, unknown>
  embed?: unknown
  labels?: {val: string}[]
  indexedAt?: string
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
    indexedAt,
    labels,
    embed,
  } as unknown as app.bsky.feed.defs.PostView
}

function labels(...values: string[]) {
  return values.map(val => ({val}))
}

describe('getPostShareUrl', () => {
  it('builds the public post URL with the share parameter', () => {
    expect(getPostShareUrl(makePost())).toBe(
      'https://campus.example/profile/alice.campus/post/3kabc?share=demo',
    )
  })
})

describe('getPostSourceLabel', () => {
  it('labels local posts as Open Campus', () => {
    expect(getPostSourceLabel(makePost())).toBe('Open Campus')
  })

  it('labels dlxy and xym synced post labels', () => {
    expect(getPostSourceLabel(makePost({labels: labels('synced-dlxy')}))).toBe(
      'Dora Campus',
    )
    expect(getPostSourceLabel(makePost({labels: labels('synced-xym')}))).toBe(
      'Campus Meow',
    )
  })

  it('labels dlxy mirrors', () => {
    expect(
      getPostSourceLabel(makePost({author: {labels: labels('mirror-dlxy')}})),
    ).toBe('Dora Campus')
  })

  it('labels xym mirrors', () => {
    expect(
      getPostSourceLabel(makePost({author: {labels: labels('mirror-xym')}})),
    ).toBe('Campus Meow')
  })

  it('keeps migrated dlxy accounts on Open Campus', () => {
    expect(
      getPostSourceLabel(makePost({author: {labels: labels('migrated-dlxy')}})),
    ).toBe('Open Campus')
  })

  it('falls back to the legacy handle prefix', () => {
    expect(
      getPostSourceLabel(makePost({author: {handle: 'u1.dlxy.campus'}})),
    ).toBe('Dora Campus')
    expect(
      getPostSourceLabel(makePost({author: {handle: 'anon-x.xym.campus'}})),
    ).toBe('Campus Meow')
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

  it('reserves a fixed header above the body', () => {
    expect(
      getShareCardContentMaxHeight({
        cardPadding: 53,
        footerHeight: 56,
        footerMarginTop: 20,
        reservedHeight: 72,
      }),
    ).toBe(SHARE_CARD_MAX_HEIGHT - 53 * 2 - 56 - 20 - 72)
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

describe('getPostText', () => {
  it('collapses whitespace', () => {
    const post = makePost({record: {text: '  第一行\n\n第二行  '}})
    expect(getPostText(post)).toBe('第一行 第二行')
  })

  it('returns an empty string when the record is not a post', () => {
    const post = makePost({record: {$type: 'example.notAPost'}})
    expect(getPostText(post)).toBe('')
  })
})

describe('getPostCreatedAt', () => {
  it('uses the post record createdAt', () => {
    const post = makePost({
      record: {createdAt: '2026-02-03T04:05:06.000Z'},
    })
    expect(getPostCreatedAt(post)).toBe('2026-02-03T04:05:06.000Z')
  })

  it('falls back to indexedAt for a malformed record', () => {
    const post = makePost({
      record: {$type: 'example.notAPost'},
      indexedAt: '2026-03-04T05:06:07.000Z',
    })
    expect(getPostCreatedAt(post)).toBe('2026-03-04T05:06:07.000Z')
  })
})
