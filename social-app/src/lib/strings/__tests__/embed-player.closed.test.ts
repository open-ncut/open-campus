jest.mock('#/env', () => ({
  IS_WEB: false,
  OPEN_CAMPUS_CLOSED: true,
}))

import {parseEmbedPlayerFromUrl} from '#/lib/strings/embed-player'

describe('closed-mode external players', () => {
  it.each([
    'https://www.youtube.com/watch?v=abc123',
    'https://player.vimeo.com/video/123',
    'https://open.spotify.com/track/abc123',
    'https://player.twitch.tv/?channel=abc',
    'https://w.soundcloud.com/player/?url=https://soundcloud.com/a/b',
    'https://static.klipy.com/ii/abc/73/ac/file.gif?hh=200&ww=300',
  ])('refuses to build a player for %s', url => {
    expect(parseEmbedPlayerFromUrl(url)).toBeUndefined()
  })
})
