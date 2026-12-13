import {createElement as mockCreateElement, createRef} from 'react'
import {beforeEach, describe, expect, it, jest} from '@jest/globals'
import {act, render, screen} from '@testing-library/react-native'

jest.mock('#/env', () => ({
  IS_NATIVE: true,
  IS_WEB: false,
  OPEN_CAMPUS_CLOSED: true,
}))

jest.mock('@bsky.app/video', () => ({
  BlueskyVideoView: (props: Record<string, unknown>) =>
    mockCreateElement('MockBlueskyVideoView', props),
}))

jest.mock('#/state/preferences', () => ({
  useAutoplayDisabled: () => false,
}))

jest.mock('#/components/dms/MessageContext', () => ({
  useIsWithinMessage: () => false,
}))

jest.mock('#/components/Post/Embed/VideoEmbed/VideoVolumeContext', () => ({
  useVideoMuteState: () => [true, jest.fn()],
}))

jest.mock(
  '#/components/moderation/ReportDialog/ReportDialogMetadataContext',
  () => ({
    useReportDialogMetadataContext: () => null,
  }),
)

jest.mock('#/components/KeepAwake', () => ({
  KeepAwake: () => null,
}))

jest.mock('#/components/MediaInsetBorder', () => ({
  MediaInsetBorder: () => null,
}))

jest.mock('#/components/AltBadgeWithDialog', () => ({
  AltBadgeWithDialog: () => null,
}))

jest.mock('../../GifPresentationControls', () => ({
  GifPresentationControls: () => null,
}))

jest.mock('../TimeIndicator', () => ({
  TimeIndicator: () => null,
}))

jest.mock('@lingui/react', () => ({
  useLingui: () => ({
    i18n: {_: (msg: unknown) => String(msg)},
    _: (msg: unknown) => String(msg),
  }),
}))

jest.mock('#/alf', () => ({
  atoms: new Proxy(
    {},
    {
      get: () => ({}),
    },
  ),
  useTheme: () => ({
    palette: {white: '#fff'},
  }),
}))

import {setBlobAccessToken} from '#/lib/media/blobAuth'
import {VideoEmbedInnerNative} from '#/components/Post/Embed/VideoEmbed/VideoEmbedInner/VideoEmbedInnerNative'
import {type app} from '#/lexicons'

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const LOCAL_PLAYLIST = `http://localhost:3000/blobs/${CID}`
const EXTERNAL_PLAYLIST = 'https://video.example.com/playlist.m3u8'

function makeEmbed(playlist: string): app.bsky.embed.video.View {
  return {
    $type: 'app.bsky.embed.video#view',
    cid: CID,
    playlist: playlist as app.bsky.embed.video.View['playlist'],
  }
}

describe('VideoEmbedInnerNative blob authentication', () => {
  beforeEach(() => {
    setBlobAccessToken(undefined)
  })

  it('passes Authorization header for local blob playlists and updates when token changes', () => {
    setBlobAccessToken('jwt-video-1')

    render(
      <VideoEmbedInnerNative
        ref={createRef()}
        embed={makeEmbed(LOCAL_PLAYLIST)}
        setStatus={jest.fn()}
        setIsLoading={jest.fn()}
        setIsActive={jest.fn()}
        onPlaybackStart={jest.fn()}
        onPlaybackProgress={jest.fn()}
      />,
    )

    expect(
      screen.UNSAFE_getByType('MockBlueskyVideoView' as never).props.headers,
    ).toEqual({Authorization: 'Bearer jwt-video-1'})

    act(() => {
      setBlobAccessToken('jwt-video-2')
    })

    expect(
      screen.UNSAFE_getByType('MockBlueskyVideoView' as never).props.headers,
    ).toEqual({Authorization: 'Bearer jwt-video-2'})

    act(() => {
      setBlobAccessToken(undefined)
    })

    expect(
      screen.UNSAFE_getByType('MockBlueskyVideoView' as never).props.headers,
    ).toBeUndefined()
  })

  it('does not pass Authorization header for non-blob playlists', () => {
    setBlobAccessToken('jwt-video-1')

    render(
      <VideoEmbedInnerNative
        ref={createRef()}
        embed={makeEmbed(EXTERNAL_PLAYLIST)}
        setStatus={jest.fn()}
        setIsLoading={jest.fn()}
        setIsActive={jest.fn()}
        onPlaybackStart={jest.fn()}
        onPlaybackProgress={jest.fn()}
      />,
    )

    expect(
      screen.UNSAFE_getByType('MockBlueskyVideoView' as never).props.headers,
    ).toBeUndefined()
  })
})
