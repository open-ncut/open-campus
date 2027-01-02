import {type PropsWithChildren} from 'react'
import {renderHook} from '@testing-library/react-native'

import {useScrollHandlers} from '#/lib/ScrollContext'
import {Provider, useMinimalShellMode} from '#/state/shell/minimal-mode'
import {HomeHeaderModeProvider, MainScrollProvider} from './MainScrollProvider'

jest.mock('#/env', () => ({IS_NATIVE: true, IS_WEB: false}))
jest.mock('#/state/shell/shell-layout', () => ({
  useShellLayout: () => ({headerHeight: {get: () => 90}}),
}))
jest.mock('react-native-reanimated', () => ({
  useSharedValue: (initial: unknown) => {
    const {useRef} = jest.requireActual<typeof import('react')>('react')
    const ref = useRef(initial)
    return {get: () => ref.current, set: (v: unknown) => (ref.current = v)}
  },
  withSpring: (v: number) => v,
  clamp: (v: number, min: number, max: number) =>
    Math.min(Math.max(v, min), max),
  interpolate: (v: number, [, distance]: number[]) => v / distance,
}))

function setup(active = true) {
  const {result, unmount} = renderHook(
    () => ({...useScrollHandlers(), ...useMinimalShellMode()}),
    {
      wrapper: ({children}: PropsWithChildren) => (
        <Provider>
          <HomeHeaderModeProvider>
            <MainScrollProvider fadeFooter={active}>
              {children}
            </MainScrollProvider>
          </HomeHeaderModeProvider>
        </Provider>
      ),
    },
  )
  const {onBeginDrag, onScroll, translucentFooter, footerMode} = result.current
  const event = (y: number) =>
    ({contentOffset: {y}}) as Parameters<NonNullable<typeof onScroll>>[0]
  return {
    begin: (y: number) => onBeginDrag?.(event(y), {}),
    scroll: (y: number) => onScroll?.(event(y), {}),
    translucentFooter,
    footerMode,
    unmount,
  }
}

it('fades only the background and restores it on reversal or return to top', () => {
  const {begin, scroll, translucentFooter, footerMode, unmount} = setup()
  scroll(300)
  expect(translucentFooter.get()).toBe(false)
  begin(0)
  scroll(45)
  expect(translucentFooter.get()).toBe(false)
  scroll(200)
  expect(translucentFooter.get()).toBe(true)
  expect(footerMode.get()).toBe(0)
  scroll(199)
  expect(translucentFooter.get()).toBe(true)
  scroll(180)
  expect(translucentFooter.get()).toBe(false)
  scroll(250)
  scroll(0)
  expect(translucentFooter.get()).toBe(false)
  scroll(300)
  expect(translucentFooter.get()).toBe(true)
  unmount()
  expect(translucentFooter.get()).toBe(false)
})

it('leaves the active feed in control when another list scrolls', () => {
  const {begin, scroll, translucentFooter} = setup(false)
  begin(0)
  scroll(300)
  expect(translucentFooter.get()).toBe(false)
  translucentFooter.set(true)
  scroll(0)
  expect(translucentFooter.get()).toBe(true)
})
