import {useImperativeHandle} from 'react'
import {act, render} from '@testing-library/react-native'

import {useDialogControl} from '#/components/Dialog/context'
import {createLazyDialog} from '#/components/Dialog/LazyDialog'
import {
  type DialogControlProps,
  type DialogControlRefProps,
} from '#/components/Dialog/types'

const mockActiveDialogs = {
  current: new Map<string, React.RefObject<DialogControlRefProps | null>>(),
}

jest.mock('#/state/dialogs', () => ({
  useDialogStateContext: () => ({activeDialogs: mockActiveDialogs}),
}))
jest.mock('#/env', () => ({IS_DEV: true}))

function createDeferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(r => {
    resolve = r
  })
  return {promise, resolve}
}

beforeEach(() => {
  jest.useFakeTimers()
})

afterEach(() => {
  jest.useRealTimers()
  mockActiveDialogs.current.clear()
})

describe('createLazyDialog', () => {
  it('replays open() called before the lazy dialog chunk resolves', async () => {
    const onOpen = jest.fn()
    const onClose = jest.fn()

    function FakeDialog({control}: {control: DialogControlProps}) {
      useImperativeHandle(
        control.ref,
        () => ({
          open: onOpen,
          close: onClose,
        }),
        [],
      )
      return null
    }

    const deferred = createDeferred<typeof FakeDialog>()
    const loader = jest.fn(() => deferred.promise)
    const LazyFakeDialog = createLazyDialog(loader, props => props.control)

    let capturedControl!: DialogControlProps
    function Harness() {
      const control = useDialogControl()
      capturedControl = control
      return <LazyFakeDialog control={control} />
    }

    render(<Harness />)

    // Call open() before the async chunk has resolved.
    act(() => {
      capturedControl.open({index: 2})
    })

    expect(loader).toHaveBeenCalledTimes(1)
    expect(onOpen).not.toHaveBeenCalled()

    // Resolve the chunk and flush Suspense + ReplayOpen effect.
    await act(async () => {
      deferred.resolve(FakeDialog)
      await deferred.promise
    })

    expect(onOpen).toHaveBeenCalledTimes(1)
    expect(onOpen).toHaveBeenCalledWith({index: 2})

    // Subsequent open() calls go straight to the mounted dialog handle.
    act(() => {
      capturedControl.open({index: 0})
    })

    expect(onOpen).toHaveBeenCalledTimes(2)
    expect(onOpen).toHaveBeenLastCalledWith({index: 0})
  })

  it('cancels a pending open if close() is called before the chunk resolves', async () => {
    const onOpen = jest.fn()
    const onCloseCb = jest.fn()

    function FakeDialog({control}: {control: DialogControlProps}) {
      useImperativeHandle(
        control.ref,
        () => ({
          open: onOpen,
          close: jest.fn(),
        }),
        [],
      )
      return null
    }

    const deferred = createDeferred<typeof FakeDialog>()
    const LazyFakeDialog = createLazyDialog(
      () => deferred.promise,
      props => props.control,
    )

    let capturedControl!: DialogControlProps
    function Harness() {
      const control = useDialogControl()
      capturedControl = control
      return <LazyFakeDialog control={control} />
    }

    render(<Harness />)

    act(() => {
      capturedControl.open({index: 1})
      capturedControl.close(onCloseCb)
    })

    expect(onCloseCb).toHaveBeenCalledTimes(1)

    await act(async () => {
      deferred.resolve(FakeDialog)
      await deferred.promise
    })

    expect(onOpen).not.toHaveBeenCalled()
  })
})
