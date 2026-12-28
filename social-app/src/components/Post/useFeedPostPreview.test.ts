import {type LayoutChangeEvent, type TextLayoutEvent} from 'react-native'
import {act, renderHook} from '@testing-library/react-native'

import {useFeedPostPreview} from './useFeedPostPreview'

let mockWeb = false
jest.mock('#/env', () => ({
  get IS_WEB() {
    return mockWeb
  },
}))

it('shows the web action only for clipped text and removes the clamp on press', () => {
  mockWeb = true
  const {result} = renderHook(useFeedPostPreview)
  function measure(scrollHeight: number) {
    const target = {clientHeight: 160, scrollHeight}
    const event = {nativeEvent: {target}} as unknown as LayoutChangeEvent
    act(() => result.current.textProps.onLayout?.(event))
  }

  expect(result.current.textProps.numberOfLines).toBe(8)
  measure(160)
  expect(result.current.showMore).toBe(false)
  measure(161)
  expect(result.current.showMore).toBe(false)
  measure(180)
  expect(result.current.showMore).toBe(true)
  measure(160)
  expect(result.current.showMore).toBe(false)
  measure(500)
  expect(result.current.showMore).toBe(true)
  act(() => result.current.expand())
  expect(result.current.textProps.numberOfLines).toBeUndefined()
  expect(result.current.showMore).toBe(false)
})

it('checks one extra native line and measures again after rotation', () => {
  mockWeb = false
  const {result} = renderHook(useFeedPostPreview)
  function layout(width: number) {
    const event = {nativeEvent: {layout: {width}}} as LayoutChangeEvent
    act(() => result.current.textProps.onLayout?.(event))
  }
  function lines(count: number) {
    const event = {
      nativeEvent: {lines: Array.from({length: count})},
    } as TextLayoutEvent
    act(() => result.current.textProps.onTextLayout?.(event))
  }

  layout(320)
  expect(result.current.textProps.numberOfLines).toBe(9)
  lines(9)
  expect(result.current.textProps.numberOfLines).toBe(8)
  lines(8)
  expect(result.current.showMore).toBe(true)
  layout(600)
  lines(8)
  expect(result.current.showMore).toBe(false)
})
