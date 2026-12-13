import {createProxiedUrl, toShareUrl} from './url-helpers'

jest.mock('#/env', () => ({
  OPEN_CAMPUS_CLOSED: false,
}))

const env = jest.requireMock<{OPEN_CAMPUS_CLOSED: boolean}>('#/env')

describe('createProxiedUrl', () => {
  afterEach(() => {
    env.OPEN_CAMPUS_CLOSED = false
  })

  it('wraps external URLs in the redirect service in public mode', () => {
    expect(createProxiedUrl('https://example.com/x?y=1')).toBe(
      'https://go.bsky.app/redirect?u=https%3A%2F%2Fexample.com%2Fx%3Fy%3D1',
    )
  })

  it('returns external URLs directly in closed mode', () => {
    env.OPEN_CAMPUS_CLOSED = true
    expect(createProxiedUrl('https://example.com/x?y=1')).toBe(
      'https://example.com/x?y=1',
    )
  })

  it('leaves non-http URLs alone', () => {
    expect(createProxiedUrl('mailto:hi@example.com')).toBe(
      'mailto:hi@example.com',
    )
  })
})

describe('toShareUrl', () => {
  it('keeps the query string out of the path', () => {
    expect(
      toShareUrl(
        '/profile/y.open.oak.md/post/3n3u7ser2ds25?share=sc_7c699ffd8411474dbf7227a8c01047c8',
      ),
    ).toBe(
      'https://bsky.app/profile/y.open.oak.md/post/3n3u7ser2ds25?share=sc_7c699ffd8411474dbf7227a8c01047c8',
    )
  })

  it('keeps a fragment separate from the path', () => {
    expect(toShareUrl('/profile/alice.test/post/3kabc#reply')).toBe(
      'https://bsky.app/profile/alice.test/post/3kabc#reply',
    )
  })

  it('passes absolute http URLs through unchanged', () => {
    expect(
      toShareUrl('https://campus.example/profile/alice.test/post/3kabc?x=1'),
    ).toBe('https://campus.example/profile/alice.test/post/3kabc?x=1')
  })
})
