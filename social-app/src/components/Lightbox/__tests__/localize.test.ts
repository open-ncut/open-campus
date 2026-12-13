import {localizeLightboxImages} from '#/components/Lightbox/localize'
import {type ImageSource} from '#/components/Lightbox/types'

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const LOCAL = `http://localhost:3000/blobs/${CID}`
const EXTERNAL = 'https://cdn.bsky.app/img/feed_fullsize/plain/did/x'

function image(uri: string): ImageSource {
  return {
    uri,
    thumbUri: uri,
    dimensions: null,
    thumbDimensions: null,
    thumbRect: null,
    type: 'image',
  }
}

describe('localizeLightboxImages', () => {
  it('keeps local images and remaps the selected index', () => {
    const result = localizeLightboxImages(
      [image(EXTERNAL), image(LOCAL), image('/blobs/' + CID)],
      1,
    )

    expect(result?.index).toBe(0)
    expect(result?.images.map(item => item.uri)).toEqual([LOCAL, LOCAL])
  })

  it('opens the nearest surviving image when the selected one is external', () => {
    const result = localizeLightboxImages(
      [image(LOCAL), image(EXTERNAL), image(LOCAL)],
      1,
    )

    expect(result?.index).toBe(1)
    expect(result?.images).toHaveLength(2)
  })

  it('does not open when every image is external', () => {
    expect(localizeLightboxImages([image(EXTERNAL)], 0)).toBeUndefined()
  })

  it('rewrites an external thumbnail to the local full-size URI', () => {
    const result = localizeLightboxImages(
      [{...image(LOCAL), thumbUri: EXTERNAL}],
      0,
    )

    expect(result?.images[0].thumbUri).toBe(LOCAL)
  })
})
