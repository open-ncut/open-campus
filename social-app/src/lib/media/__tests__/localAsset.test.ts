import {isLocalAssetUrl, resolveLocalAssetUrl} from '#/lib/media/localAsset'

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const LOCAL_BLOB = `http://localhost:3000/blobs/${CID}`

describe('localAsset', () => {
  it.each([
    CID,
    `cid:${CID}`,
    `/blobs/${CID}`,
    LOCAL_BLOB,
    'file:///data/user/0/cache/photo.jpg',
    'blob:http://localhost:8081/1234',
    'data:image/jpeg;base64,AAAA',
    'data:video/mp4;base64,AAAA',
    'https://img.xiaoyuancat.com/image/24420586-8654-447e-8c21-385c8939b00c.jpg',
  ])('accepts local asset %s', value => {
    expect(isLocalAssetUrl(value)).toBe(true)
  })

  it.each([
    'https://example.com/photo.jpg',
    'https://file.dolacc.com/avatar.jpg',
    'http://img.xiaoyuancat.com/image/photo.jpg',
    'https://evil.img.xiaoyuancat.com/image/photo.jpg',
    'https://img.xiaoyuancat.com:8443/image/photo.jpg',
    'https://user@img.xiaoyuancat.com/image/photo.jpg',
    'https://img.xiaoyuancat.com/image/photo.jpg?token=1',
    'https://img.xiaoyuancat.com/image/../secret.jpg',
    'http://localhost:3001/blobs/' + CID,
    'https://cdn.bsky.app/img/avatar/plain/did/x',
    'https://cardyb.bsky.app/v1/favicon?url=https%3A%2F%2Fexample.com',
    'https://gifs.bsky.app/klipy/v2/featured',
    'https://video.bsky.app/watch/x',
    '//example.com/photo.jpg',
    `/blobs/not-a-cid`,
    `/blobs/${CID}?redirect=https://example.com`,
    'data:text/html;base64,AAAA',
    'javascript:alert(1)',
    '/proxy/image?url=https%3A%2F%2Fexample.com',
    '',
    undefined,
  ])('rejects non-local asset %s', value => {
    expect(isLocalAssetUrl(value)).toBe(false)
  })

  it('rebases accepted blob references onto the configured service', () => {
    expect(resolveLocalAssetUrl(`cid:${CID}`)).toBe(LOCAL_BLOB)
    expect(resolveLocalAssetUrl(`/blobs/${CID}`)).toBe(LOCAL_BLOB)
    expect(resolveLocalAssetUrl(LOCAL_BLOB)).toBe(LOCAL_BLOB)
  })

  it('accepts the web page origin even when the build service differs', () => {
    const originalWindow = globalThis.window
    Object.defineProperty(globalThis, 'window', {
      configurable: true,
      value: {location: {origin: 'https://campus.example.edu'}},
    })

    try {
      expect(
        resolveLocalAssetUrl(`https://campus.example.edu/blobs/${CID}`),
      ).toBe(`https://campus.example.edu/blobs/${CID}`)
      expect(
        resolveLocalAssetUrl(`https://evil.example/blobs/${CID}`),
      ).toBeUndefined()
    } finally {
      if (originalWindow) {
        Object.defineProperty(globalThis, 'window', {
          configurable: true,
          value: originalWindow,
        })
      } else {
        delete (globalThis as {window?: unknown}).window
      }
    }
  })
})
