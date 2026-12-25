import {isValidElement, lazy, Suspense, useEffect, useState} from 'react'
import {nanoid} from 'nanoid/non-secure'

import {DURATION} from '#/components/Toast/const'
import {
  Icon as ToastIcon,
  Outer as ToastOuter,
  Text as ToastText,
  ToastConfigProvider,
} from '#/components/Toast/Toast'
import {type BaseToastOptions} from '#/components/Toast/types'
import {
  dismissToast,
  hasPendingToasts,
  showToast,
  subscribeToastOutlet,
} from '#/components/Toast/webToast'

export {DURATION} from '#/components/Toast/const'
export * from '#/components/Toast/Toast'
export {type ToastType} from '#/components/Toast/types'

/**
 * Toasts are rendered in a global outlet, which is placed at the top of the
 * component tree.
 */
const LazyWebToaster = lazy(() =>
  import('#/components/Toast/WebToaster').then(m => ({
    default: m.WebToaster,
  })),
)

export function ToastOutlet() {
  const [mounted, setMounted] = useState(false)

  useEffect(() => {
    if (hasPendingToasts()) setMounted(true)
    return subscribeToastOutlet(() => setMounted(true))
  }, [])

  if (!mounted) return null

  return (
    <Suspense fallback={null}>
      <LazyWebToaster />
    </Suspense>
  )
}

/**
 * Access the full Sonner API
 */
export const api = {dismiss: dismissToast}

/**
 * Our base toast API, using the `Toast` export of this file.
 */
export function show(
  content: React.ReactNode,
  {type = 'default', ...options}: BaseToastOptions = {},
) {
  const id = nanoid()

  if (typeof content === 'string') {
    showToast(
      <ToastConfigProvider id={id} type={type}>
        <ToastOuter>
          <ToastIcon />
          <ToastText>{content}</ToastText>
        </ToastOuter>
      </ToastConfigProvider>,
      {
        ...options,
        unstyled: true, // required on web
        id,
        duration: options?.duration ?? DURATION,
      },
    )
  } else if (isValidElement(content)) {
    showToast(
      <ToastConfigProvider id={id} type={type}>
        {content}
      </ToastConfigProvider>,
      {
        ...options,
        unstyled: true, // required on web
        id,
        duration: options?.duration ?? DURATION,
      },
    )
  } else {
    throw new Error(
      `Toast can be a string or a React element, got ${typeof content}`,
    )
  }
}
