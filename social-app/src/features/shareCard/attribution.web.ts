import {createShareAttribution} from './attribution-utils'

function getLocalStorage(): Storage | undefined {
  if (typeof window === 'undefined') return undefined
  try {
    return window.localStorage
  } catch {
    return undefined
  }
}

const attribution = createShareAttribution({
  get: key => {
    try {
      return getLocalStorage()?.getItem(key) ?? undefined
    } catch {
      return undefined
    }
  },
  set: (key, value) => {
    try {
      getLocalStorage()?.setItem(key, value)
    } catch {}
  },
  remove: key => {
    try {
      getLocalStorage()?.removeItem(key)
    } catch {}
  },
})

export const setShareCardId = attribution.setShareCardId
export const getShareCardId = attribution.getShareCardId
export const clearShareCardId = attribution.clearShareCardId
export const shouldTrackShareScan = attribution.shouldTrackShareScan
export const shouldTrackPostView = attribution.shouldTrackPostView
