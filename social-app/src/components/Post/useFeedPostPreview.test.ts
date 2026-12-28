import {type LayoutChangeEvent} from 'react-native'
import {act, renderHook} from '@testing-library/react-native'

import {useFeedPostPreview} from './useFeedPostPreview'

function layoutEvent(width: number, height: number): LayoutChangeEvent {
  return {
    nativeEvent: {layout: {width, height, x: 0, y: 0}},
  } as LayoutChangeEvent
}

it('renders unclamped first, clamps when height exceeds 10 lines, and ignores clamped relayout', () => {
  const {result} = renderHook(() => useFeedPostPreview({lineHeight: 20}))

  expect(result.current.textProps.numberOfLines).toBeUndefined()
  expect(result.current.showMore).toBe(false)

  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 160)))
  expect(result.current.showMore).toBe(false)
  expect(result.current.textProps.numberOfLines).toBeUndefined()

  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 200)))
  expect(result.current.showMore).toBe(false)
  expect(result.current.textProps.numberOfLines).toBeUndefined()

  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 210)))
  expect(result.current.showMore).toBe(false)
  expect(result.current.textProps.numberOfLines).toBeUndefined()

  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 220)))
  expect(result.current.showMore).toBe(true)
  expect(result.current.textProps.numberOfLines).toBe(8)

  // Clamped height at the same width must not unclamp and oscillate.
  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 160)))
  expect(result.current.showMore).toBe(true)
  expect(result.current.textProps.numberOfLines).toBe(8)
})

it('unclamps to re-measure on width change', () => {
  const {result} = renderHook(() => useFeedPostPreview({lineHeight: 20}))

  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 220)))
  expect(result.current.showMore).toBe(true)
  expect(result.current.textProps.numberOfLines).toBe(8)

  act(() => result.current.textProps.onLayout?.(layoutEvent(600, 160)))
  expect(result.current.showMore).toBe(false)
  expect(result.current.textProps.numberOfLines).toBeUndefined()

  act(() => result.current.textProps.onLayout?.(layoutEvent(600, 160)))
  expect(result.current.showMore).toBe(false)
  expect(result.current.textProps.numberOfLines).toBeUndefined()
})

it('subtracts bottomInset before comparing height', () => {
  const {result} = renderHook(() =>
    useFeedPostPreview({lineHeight: 20, bottomInset: 14}),
  )

  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 200 + 14)))
  expect(result.current.showMore).toBe(false)
  expect(result.current.textProps.numberOfLines).toBeUndefined()
})

it('removes clamping and layout listener on expand', () => {
  const {result} = renderHook(() => useFeedPostPreview({lineHeight: 20}))

  act(() => result.current.textProps.onLayout?.(layoutEvent(320, 220)))
  expect(result.current.showMore).toBe(true)

  act(() => result.current.expand())
  expect(result.current.textProps).toEqual({})
  expect(result.current.showMore).toBe(false)
})
