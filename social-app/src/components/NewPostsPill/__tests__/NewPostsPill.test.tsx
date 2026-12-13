import {createElement as mockCreateElement} from 'react'
import {beforeEach, describe, expect, it, jest} from '@jest/globals'
import {i18n} from '@lingui/core'
import {render, screen} from '@testing-library/react-native'

jest.mock('#/env', () => ({
  IS_NATIVE: true,
  IS_WEB: false,
  OPEN_CAMPUS_CLOSED: true,
}))

jest.mock('react-native-svg', () => ({
  __esModule: true,
  default: (props: Record<string, unknown>) =>
    mockCreateElement('MockSvg', props),
  Circle: (props: Record<string, unknown>) =>
    mockCreateElement('MockSvgCircle', props),
  Defs: (props: Record<string, unknown>) =>
    mockCreateElement('MockSvgDefs', props),
  G: (props: Record<string, unknown>) => mockCreateElement('MockSvgG', props),
  Image: (props: Record<string, unknown>) =>
    mockCreateElement('MockSvgImage', props),
  Mask: (props: Record<string, unknown>) =>
    mockCreateElement('MockSvgMask', props),
}))

jest.mock('react-native-reanimated', () => ({
  __esModule: true,
  default: {
    View: (props: Record<string, unknown>) =>
      mockCreateElement('MockAnimatedView', props),
  },
  Easing: {
    out: (fn: unknown) => fn,
    in: (fn: unknown) => fn,
    quad: (x: number) => x,
  },
  useAnimatedStyle: () => ({}),
  useReducedMotion: () => true,
  useSharedValue: (initial: number) => ({
    get: () => initial,
    set: () => {},
  }),
  withTiming: (value: number) => value,
}))

jest.mock('#/lib/custom-animations/PressableScale', () => ({
  PressableScale: (props: Record<string, unknown>) =>
    mockCreateElement('MockPressableScale', props),
}))

jest.mock('@lingui/react', () => ({
  Trans: ({children}: {children: unknown}) => children,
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
    palette: {primary_500: '#0085ff', white: '#fff'},
    atoms: {
      shadow_md: {},
      bg_contrast_25: {backgroundColor: '#eee'},
    },
  }),
}))

jest.mock('#/components/GlassView', () => ({
  IS_GLASS_AVAILABLE: false,
  GlassView: (props: Record<string, unknown>) =>
    mockCreateElement('MockGlassView', props),
}))

jest.mock('#/components/SubtleHover', () => ({
  SubtleHover: () => null,
}))

import {NewPostsPill} from '#/components/NewPostsPill'

const mockEnv = jest.requireMock<{IS_NATIVE: boolean; IS_WEB: boolean}>('#/env')

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const LOCAL_AVATAR = `http://localhost:3000/blobs/${CID}`
const FALLBACK_AVATAR = 'https://img.xiaoyuancat.com/avatar.jpg'

describe('NewPostsPill facepile native blob guard', () => {
  beforeEach(() => {
    i18n.load('en', {})
    i18n.activate('en')
    mockEnv.IS_NATIVE = true
    mockEnv.IS_WEB = false
  })

  it('skips SVG Image for local blob avatars on native while preserving circle placeholders and non-blob avatars', () => {
    render(
      <NewPostsPill
        visible
        variant="newPosts"
        count={5}
        authors={[
          {did: 'did:example:1', avatar: LOCAL_AVATAR},
          {did: 'did:example:2', avatar: FALLBACK_AVATAR},
        ]}
        onPress={jest.fn()}
      />,
    )

    const svgImages = screen.UNSAFE_queryAllByType('MockSvgImage' as never)
    expect(svgImages).toHaveLength(1)
    expect(svgImages[0].props.href).toBe(FALLBACK_AVATAR)

    // Both authors still have their mask circles + placeholder circles
    const groups = screen.UNSAFE_queryAllByType('MockSvgG' as never)
    expect(groups).toHaveLength(2)
  })

  it('keeps SVG Image for local blob avatars on web', () => {
    mockEnv.IS_NATIVE = false
    mockEnv.IS_WEB = true

    render(
      <NewPostsPill
        visible
        variant="newPosts"
        count={5}
        authors={[{did: 'did:example:1', avatar: LOCAL_AVATAR}]}
        onPress={jest.fn()}
      />,
    )

    const svgImages = screen.UNSAFE_queryAllByType('MockSvgImage' as never)
    expect(svgImages).toHaveLength(1)
    expect(svgImages[0].props.href).toBe(LOCAL_AVATAR)
  })
})
