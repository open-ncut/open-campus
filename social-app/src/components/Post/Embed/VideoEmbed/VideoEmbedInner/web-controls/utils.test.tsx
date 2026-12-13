import {type RefObject, useEffect} from 'react'
import {act, render} from '@testing-library/react-native'

import {useVideoElement} from './utils'

jest.mock('#/components/Post/Embed/VideoEmbed/VideoVolumeContext', () => ({
  useVideoVolumeState: () => [1, jest.fn()],
}))
jest.mock('#/logger', () => ({
  logger: {warn: jest.fn()},
}))

function createMockVideo(readyState: number) {
  const listeners = new Map<string, Set<EventListener>>()
  const play = jest.fn(() => Promise.resolve())
  const pause = jest.fn()

  const video = {
    readyState,
    currentTime: 0,
    duration: 0,
    muted: true,
    paused: true,
    ended: false,
    volume: 1,
    play,
    pause,
    addEventListener(type: string, listener: EventListener) {
      let set = listeners.get(type)
      if (!set) {
        set = new Set()
        listeners.set(type, set)
      }
      set.add(listener)
    },
    dispatch(type: string) {
      listeners.get(type)?.forEach(listener => listener(new Event(type)))
    },
  }

  return video as unknown as HTMLVideoElement & {
    play: jest.Mock
    pause: jest.Mock
    dispatch: (type: string) => void
  }
}

function Harness({
  videoRef,
  progressive,
  onReady,
}: {
  videoRef: RefObject<HTMLVideoElement | null>
  progressive?: boolean
  onReady: (api: ReturnType<typeof useVideoElement>) => void
}) {
  const api = useVideoElement(videoRef, {progressive})
  useEffect(() => {
    onReady(api)
  }, [api, onReady])
  return null
}

beforeAll(() => {
  if (typeof globalThis.HTMLMediaElement === 'undefined') {
    ;(
      globalThis as unknown as {HTMLMediaElement: {HAVE_FUTURE_DATA: number}}
    ).HTMLMediaElement = {HAVE_FUTURE_DATA: 3}
  }
})

it('calls video.play() immediately in progressive mode even before HAVE_FUTURE_DATA', () => {
  const video = createMockVideo(0)
  const videoRef = {current: video}
  let api!: ReturnType<typeof useVideoElement>

  render(
    <Harness
      videoRef={videoRef}
      progressive
      onReady={next => {
        api = next
      }}
    />,
  )

  act(() => {
    api.play()
  })

  expect(video.play).toHaveBeenCalledTimes(1)
})

it('defers video.play() until canplay in non-progressive (HLS) mode when readyState < HAVE_FUTURE_DATA', async () => {
  const video = createMockVideo(0)
  const videoRef = {current: video}
  let api!: ReturnType<typeof useVideoElement>

  render(
    <Harness
      videoRef={videoRef}
      progressive={false}
      onReady={next => {
        api = next
      }}
    />,
  )

  act(() => {
    api.play()
  })
  expect(video.play).not.toHaveBeenCalled()

  await act(async () => {
    video.dispatch('canplay')
    await Promise.resolve()
  })
  expect(video.play).toHaveBeenCalledTimes(1)
})
