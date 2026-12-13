import {createContext, useCallback, useContext, useState} from 'react'

import {DISCOVER_FEED_URI} from '#/lib/constants'
import {type FeedDescriptor} from '#/state/queries/post-feed'
import {useSession} from '#/state/session'
import {IS_WEB} from '#/env'
import {account} from '#/storage'

type StateContext = FeedDescriptor | null
type SetContext = (v: FeedDescriptor) => void

const stateContext = createContext<StateContext>(null)
stateContext.displayName = 'SelectedFeedStateContext'
const setContext = createContext<SetContext>((_: string) => {})
setContext.displayName = 'SelectedFeedSetContext'

const LEGACY_DEFAULT_HOME_FEED = `feedgen|${DISCOVER_FEED_URI}`

/**
 * Earlier builds landed users on Discover, which mixes mirrored campus feed
 * content into the timeline. Move anyone still parked on that default over to
 * Following once; an explicitly chosen feed is remembered as usual afterwards.
 */
function migrateLegacyDefaultHomeFeed(did?: string): boolean {
  if (!did || account.get([did, 'homeFeedDefaultMigrated'])) return false
  account.set([did, 'homeFeedDefaultMigrated'], true)

  const stored = account.get([did, 'lastSelectedHomeFeed'])
  const storedForTab = IS_WEB
    ? sessionStorage.getItem('lastSelectedHomeFeed')
    : null
  if (
    stored !== LEGACY_DEFAULT_HOME_FEED &&
    storedForTab !== LEGACY_DEFAULT_HOME_FEED
  ) {
    return false
  }

  account.remove([did, 'lastSelectedHomeFeed'])
  if (IS_WEB) {
    try {
      sessionStorage.removeItem('lastSelectedHomeFeed')
    } catch {}
  }
  return true
}

function getInitialFeed(did?: string): FeedDescriptor | null {
  if (IS_WEB) {
    if (window.location.pathname === '/') {
      const params = new URLSearchParams(window.location.search)
      const feedFromUrl = params.get('feed')
      if (feedFromUrl) {
        // If explicitly booted from a link like /?feed=..., prefer that.
        return feedFromUrl as FeedDescriptor
      }
    }
  }

  if (migrateLegacyDefaultHomeFeed(did)) {
    return 'following'
  }

  if (IS_WEB) {
    const feedFromSession = sessionStorage.getItem('lastSelectedHomeFeed')
    if (feedFromSession) {
      // Fall back to a previously chosen feed for this browser tab.
      return feedFromSession as FeedDescriptor
    }
  }

  if (did) {
    const feedFromStorage = account.get([did, 'lastSelectedHomeFeed'])
    if (feedFromStorage) {
      // Fall back to the last chosen one across all tabs.
      return feedFromStorage as FeedDescriptor
    }
  }

  return null
}

export function Provider({children}: React.PropsWithChildren<{}>) {
  const {currentAccount} = useSession()
  const [state, setState] = useState(() => getInitialFeed(currentAccount?.did))

  const saveState = useCallback(
    (feed: FeedDescriptor) => {
      setState(feed)
      if (IS_WEB) {
        try {
          sessionStorage.setItem('lastSelectedHomeFeed', feed)
        } catch {}
      }
      if (currentAccount?.did) {
        account.set([currentAccount?.did, 'lastSelectedHomeFeed'], feed)
      }
    },
    [currentAccount?.did],
  )

  return (
    <stateContext.Provider value={state}>
      <setContext.Provider value={saveState}>{children}</setContext.Provider>
    </stateContext.Provider>
  )
}

export function useSelectedFeed() {
  return useContext(stateContext)
}

export function useSetSelectedFeed() {
  return useContext(setContext)
}
