import {
  type ComponentType,
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from 'react'

import {
  type DialogControlProps,
  type DialogControlRefProps,
} from '#/components/Dialog/types'

type OpenArgs = Parameters<DialogControlRefProps['open']>[0]

function PendingOpenCapture({
  control,
  onRequestOpen,
  onRequestClose,
}: {
  control: DialogControlProps
  onRequestOpen: (options?: OpenArgs) => void
  onRequestClose: (cb?: () => void) => void
}) {
  // Attach the temporary handle inside this child (and Suspense fallback)
  // rather than on the LazyDialog wrapper itself: a parent's layout effect runs
  // after its children, so calling useImperativeHandle on the wrapper would
  // overwrite Dialog.Outer's real handle once the lazy chunk mounts.
  useImperativeHandle(
    control.ref,
    () => ({
      open: onRequestOpen,
      close: onRequestClose,
    }),
    [onRequestOpen, onRequestClose],
  )
  return null
}

function ReplayOpen({
  control,
  options,
  onDone,
}: {
  control: DialogControlProps
  options?: OpenArgs
  onDone: () => void
}) {
  const replayedRef = useRef(false)
  useEffect(() => {
    if (replayedRef.current) return
    replayedRef.current = true
    control.open(options)
    onDone()
  }, [control, options, onDone])
  return null
}

export function createLazyDialog<P extends object>(
  loader: () => Promise<ComponentType<P>>,
  useControl: (props: P) => DialogControlProps,
) {
  let promise: Promise<{default: ComponentType<P>}> | null = null
  const load = () => {
    if (!promise) {
      promise = loader()
        .then(Component => ({default: Component}))
        .catch(err => {
          promise = null
          throw err
        })
    }
    return promise
  }
  const Impl = lazy(load)

  return function LazyDialog(props: P) {
    const control = useControl(props)
    const [shouldMount, setShouldMount] = useState(false)
    const [pendingOpen, setPendingOpen] = useState<{
      options?: OpenArgs
    } | null>(null)

    const handleRequestOpen = useCallback((options?: OpenArgs) => {
      setPendingOpen({options})
      setShouldMount(true)
    }, [])

    const handleRequestClose = useCallback((cb?: () => void) => {
      setPendingOpen(null)
      cb?.()
    }, [])

    const handleReplayed = useCallback(() => {
      setPendingOpen(null)
    }, [])

    if (!shouldMount) {
      return (
        <PendingOpenCapture
          control={control}
          onRequestOpen={handleRequestOpen}
          onRequestClose={handleRequestClose}
        />
      )
    }

    return (
      <Suspense
        fallback={
          <PendingOpenCapture
            control={control}
            onRequestOpen={handleRequestOpen}
            onRequestClose={handleRequestClose}
          />
        }>
        <Impl {...props} />
        {pendingOpen ? (
          <ReplayOpen
            control={control}
            options={pendingOpen.options}
            onDone={handleReplayed}
          />
        ) : null}
      </Suspense>
    )
  }
}
