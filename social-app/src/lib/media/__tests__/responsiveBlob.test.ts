import {
  buildResponsiveAvatarSource,
  buildResponsiveThumbSource,
  isResizableLocalBlobUrl,
} from '#/lib/media/responsiveBlob'

jest.mock('#/env', () => ({IS_WEB: true}))

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'

describe('responsiveBlob', () => {
  it('recognizes canonical local blob URLs only', () => {
    expect(isResizableLocalBlobUrl(`/blobs/${CID}`)).toBe(true)
    expect(
      isResizableLocalBlobUrl(`https://staging.open.oak.md/blobs/${CID}`),
    ).toBe(true)
    expect(isResizableLocalBlobUrl(`/blobs/${CID}?w=360`)).toBe(false)
    expect(isResizableLocalBlobUrl('https://img.xiaoyuancat.com/a.jpg')).toBe(
      false,
    )
    expect(isResizableLocalBlobUrl('blob:https://open.oak.md/123')).toBe(false)
  })

  it('builds srcset and sizes for web grid and single thumbnails', () => {
    const uri = `/blobs/${CID}`
    expect(buildResponsiveThumbSource(uri, 'grid')).toEqual({
      uri: `${uri}?w=360`,
      srcset: `${uri}?w=240 240w, ${uri}?w=360 360w, ${uri}?w=640 640w`,
      sizes: '(max-width: 600px) 45vw, 270px',
    })
    expect(buildResponsiveThumbSource(uri, 'single')).toEqual({
      uri: `${uri}?w=640`,
      srcset: `${uri}?w=360 360w, ${uri}?w=640 640w, ${uri}?w=960 960w`,
      sizes: '(max-width: 600px) 88vw, 540px',
    })
  })

  it('leaves non-blob URLs untouched', () => {
    const ext = 'https://img.xiaoyuancat.com/photo.jpg'
    expect(buildResponsiveThumbSource(ext, 'grid')).toEqual({uri: ext})
    expect(buildResponsiveAvatarSource(ext, 42)).toEqual({uri: ext})
  })

  it('builds 1x/2x srcset for web avatars', () => {
    const uri = `/blobs/${CID}`
    expect(buildResponsiveAvatarSource(uri, 42)).toEqual({
      uri: `${uri}?w=96`,
      srcset: `${uri}?w=96 1x, ${uri}?w=240 2x`,
    })
    expect(buildResponsiveAvatarSource(uri, 90)).toEqual({
      uri: `${uri}?w=240`,
      srcset: `${uri}?w=240 1x, ${uri}?w=360 2x`,
    })
  })
})
