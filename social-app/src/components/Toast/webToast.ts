import {type ReactNode} from 'react'

type ToastFn = (
  node: ReactNode,
  options?: Record<string, unknown>,
) => unknown
type DismissFn = (id?: string | number) => unknown

type PendingToast = {
  node: ReactNode
  options?: Record<string, unknown>
}

const listeners = new Set<() => void>()
const pending: PendingToast[] = []
let toastFn: ToastFn | null = null
let dismissFn: DismissFn | null = null

export function subscribeToastOutlet(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function notifyToastOutlet() {
  for (const listener of listeners) listener()
}

export function hasPendingToasts(): boolean {
  return pending.length > 0
}

export function registerSonner(api: {
  toast: ToastFn
  dismiss: DismissFn
}) {
  toastFn = api.toast
  dismissFn = api.dismiss
  const queued = pending.splice(0)
  for (const item of queued) {
    api.toast(item.node, item.options)
  }
}

export function showToast(node: ReactNode, options?: Record<string, unknown>) {
  if (toastFn) {
    toastFn(node, options)
  } else {
    pending.push({node, options})
    notifyToastOutlet()
  }
}

export function dismissToast(id?: string | number) {
  if (dismissFn) {
    return dismissFn(id)
  }
  if (id === undefined) {
    pending.length = 0
  } else {
    const index = pending.findIndex(item => item.options?.id === id)
    if (index !== -1) pending.splice(index, 1)
  }
  return id
}
