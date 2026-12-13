import {createElement as mockCreateElement, useRef as mockUseRef} from 'react'
import {
  type StyleProp,
  StyleSheet,
  Text as mockText,
  View as mockView,
  type ViewStyle,
} from 'react-native'
import {fireEvent, render, screen} from '@testing-library/react-native'

import {AutoSizedImage} from '#/components/images/AutoSizedImage'
import {type app} from '#/lexicons'

const CID = 'bafkreibq3lmclwphfiidatqr3jkvwrrxpcj3k27kb2zyx4gd4wngevqmta'
const image: app.bsky.embed.images.ViewImage = {
  thumb: `http://localhost:3000/blobs/${CID}`,
  fullsize: `http://localhost:3000/blobs/${CID}`,
  alt: '',
  aspectRatio: undefined,
}

jest.mock('#/alf', () => {
  const atoms = new Proxy({}, {get: () => ({})})
  const theme = {
    name: 'light',
    palette: new Proxy({}, {get: () => '#000'}),
    atoms: new Proxy({}, {get: () => ({})}),
  }
  return {
    atoms,
    useTheme: () => theme,
    web: (style: unknown) => style,
  }
})
jest.mock('#/state/preferences/large-alt-badge', () => ({
  useLargeAltBadgeEnabled: () => false,
}))
jest.mock('#/components/MediaInsetBorder', () => ({
  MediaInsetBorder: () => null,
}))
jest.mock('#/components/Typography', () => {
  return {Text: mockText}
})
jest.mock('#/components/icons/ArrowsDiagonal', () => ({
  ArrowsDiagonalOut_Stroke2_Corner0_Rounded: () => null,
}))
jest.mock('#/env', () => ({IS_NATIVE: false}))
jest.mock('@bsky.app/alf', () => ({utils: {alpha: () => '#000'}}))
jest.mock('@lingui/core/macro', () => ({
  msg: (strings: TemplateStringsArray) => ({message: strings[0]}),
}))
jest.mock('@lingui/react', () => ({
  useLingui: () => ({
    _: (value: {message: string}) => value.message,
  }),
}))
jest.mock('@lingui/react/macro', () => ({
  Trans: ({children}: {children: React.ReactNode}) => children,
}))
jest.mock('react-native-reanimated', () => {
  return {
    __esModule: true,
    default: {View: mockView},
    useAnimatedRef: () => mockUseRef(null),
  }
})
jest.mock('expo-image', () => {
  return {
    Image: (props: Record<string, unknown>) =>
      mockCreateElement('ExpoImage', props),
  }
})

function frameAspectRatio() {
  const frame = screen.getByTestId('autoSizedImageFrame')
  const style: unknown = frame.props.style
  const resolved =
    typeof style === 'function'
      ? (style as (state: {pressed: boolean}) => StyleProp<ViewStyle>)({
          pressed: false,
        })
      : style
  return (StyleSheet.flatten(resolved as StyleProp<ViewStyle>) as ViewStyle)
    .aspectRatio
}

describe('AutoSizedImage', () => {
  it('uses loaded dimensions when the record omits aspectRatio', () => {
    render(<AutoSizedImage image={image} crop="none" />)

    expect(frameAspectRatio()).toBe(1)

    fireEvent(screen.UNSAFE_getByType('ExpoImage' as never), 'load', {
      source: {width: 200, height: 100},
    })

    expect(frameAspectRatio()).toBe(2)
  })

  it('does not render an external image URL', () => {
    render(
      <AutoSizedImage
        image={{
          ...image,
          thumb: 'https://cdn.bsky.app/img/feed_thumbnail/plain/did/x',
          fullsize: 'https://cdn.bsky.app/img/feed_fullsize/plain/did/x',
        }}
        crop="none"
      />,
    )

    expect(screen.UNSAFE_queryAllByType('ExpoImage' as never)).toHaveLength(0)
  })

  it('keeps the recorded aspectRatio when the loaded image differs', () => {
    render(
      <AutoSizedImage
        image={{
          ...image,
          aspectRatio: {width: 100, height: 200},
        }}
        crop="none"
      />,
    )

    fireEvent(screen.UNSAFE_getByType('ExpoImage' as never), 'load', {
      source: {width: 200, height: 100},
    })

    expect(frameAspectRatio()).toBe(0.5)
  })
})
