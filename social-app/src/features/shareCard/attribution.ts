import {MMKV} from 'react-native-mmkv'

import {createShareAttribution} from './attribution-utils'

const storage = new MMKV({id: 'open-campus-share-card'})
const attribution = createShareAttribution({
  get: key => storage.getString(key),
  set: (key, value) => {
    storage.set(key, value)
  },
  remove: key => {
    storage.delete(key)
  },
})

export const setShareCardId = attribution.setShareCardId
export const getShareCardId = attribution.getShareCardId
export const clearShareCardId = attribution.clearShareCardId
export const shouldTrackShareScan = attribution.shouldTrackShareScan
export const shouldTrackPostView = attribution.shouldTrackPostView
