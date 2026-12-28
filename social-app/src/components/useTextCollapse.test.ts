import {type LayoutChangeEvent} from 'react-native'
import {act, renderHook} from '@testing-library/react-native'

import {useTextCollapse} from './useTextCollapse'

const COLLAPSE = {over: 10, to: 8}

function layoutEvent(width: number, height: number): LayoutChangeEvent {
  return {
    nativeEvent: {layout: {width, height, x: 0, y: 0}},
  } as LayoutChangeEvent
}

it('renders unclamped, clamps once height exceeds over lines, and ignores clamped relayout', () => {
  const onChange = jest.fn()
  const {result} = renderHook(useTextCollapse, {
    initialProps: {collapse: COLLAPSE, lineHeight: 20, onChange},
  })

  expect(result.current.numberOfLines).toBeUndefined()

  for (const height of [160, 200, 210]) {
    act(() => result.current.onLayout?.(layoutEvent(320, height)))
    expect(result.current.numberOfLines).toBeUndefined()
  }
  expect(onChange).not.toHaveBeenCalled()

  act(() => result.current.onLayout?.(layoutEvent(320, 220)))
  expect(result.current.numberOfLines).toBe(8)
  expect(onChange).toHaveBeenCalledTimes(1)
  expect(onChange).toHaveBeenCalledWith(true)

  // Clamped height at the same width must not unclamp and oscillate.
  act(() => result.current.onLayout?.(layoutEvent(320, 160)))
  expect(result.current.numberOfLines).toBe(8)
  expect(onChange).toHaveBeenCalledTimes(1)
})

it('unclamps to re-measure on width change', () => {
  const onChange = jest.fn()
  const {result} = renderHook(useTextCollapse, {
    initialProps: {collapse: COLLAPSE, lineHeight: 20, onChange},
  })

  act(() => result.current.onLayout?.(layoutEvent(320, 220)))
  expect(result.current.numberOfLines).toBe(8)

  act(() => result.current.onLayout?.(layoutEvent(600, 160)))
  expect(result.current.numberOfLines).toBeUndefined()
  expect(onChange).toHaveBeenLastCalledWith(false)
})

it('subtracts bottomInset before comparing height', () => {
  const onChange = jest.fn()
  const {result} = renderHook(useTextCollapse, {
    initialProps: {
      collapse: COLLAPSE,
      lineHeight: 20,
      bottomInset: 14,
      onChange,
    },
  })

  act(() => result.current.onLayout?.(layoutEvent(320, 214)))
  expect(result.current.numberOfLines).toBeUndefined()
  expect(onChange).not.toHaveBeenCalled()
})

it('forwards onLayout and stays unclamped when collapse is undefined', () => {
  const onLayout = jest.fn()
  const onChange = jest.fn()
  const {result} = renderHook(useTextCollapse, {
    initialProps: {
      collapse: undefined,
      lineHeight: 20,
      onLayout,
      onChange,
    },
  })

  const event = layoutEvent(320, 500)
  act(() => result.current.onLayout?.(event))
  expect(onLayout).toHaveBeenCalledWith(event)
  expect(result.current.numberOfLines).toBeUndefined()
  expect(onChange).not.toHaveBeenCalled()
})

it('removes clamping when collapse becomes undefined', () => {
  const onChange = jest.fn()
  const initialProps: Parameters<typeof useTextCollapse>[0] = {
    collapse: COLLAPSE,
    lineHeight: 20,
    onChange,
  }
  const {result, rerender} = renderHook(useTextCollapse, {
    initialProps,
  })

  act(() => result.current.onLayout?.(layoutEvent(320, 220)))
  expect(result.current.numberOfLines).toBe(8)

  rerender({...initialProps, collapse: undefined})
  expect(result.current.numberOfLines).toBeUndefined()
})
