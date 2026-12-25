import {createContext, useContext, useEffect, useState} from 'react'
import {AppState} from 'react-native'
import {type Client} from '@atproto/lex'

import {
  MessagesEventBusErrorCode,
  type MessagesEventBusEvent,
  type MessagesEventBusInterface,
  type MessagesEventBusParams,
} from '#/state/messages/events/types'
import {useChatClient, useSession} from '#/state/session'

type QueuedListener = {
  handler: (event: MessagesEventBusEvent) => void
  options: {convoId?: string}
  unsub?: () => void
}

type QueuedInterval = {
  interval: number
  unsub?: () => void
}

export class LazyMessagesEventBus implements MessagesEventBusInterface {
  private chatClient: Client
  private delegate: MessagesEventBusInterface | null = null
  private loadPromise: Promise<void> | null = null
  private desiredState: 'active' | 'background' | 'suspended' = 'suspended'
  private listeners = new Set<QueuedListener>()
  private intervals = new Set<QueuedInterval>()

  constructor(params: MessagesEventBusParams) {
    this.chatClient = params.chatClient
  }

  updateClient(chatClient: Client) {
    this.chatClient = chatClient
    this.delegate?.updateClient(chatClient)
  }

  getLatestRev() {
    return this.delegate?.getLatestRev()
  }

  on(
    handler: (event: MessagesEventBusEvent) => void,
    options: {convoId?: string},
  ) {
    if (this.delegate) {
      return this.delegate.on(handler, options)
    }
    const entry: QueuedListener = {handler, options}
    this.listeners.add(entry)
    return () => {
      this.listeners.delete(entry)
      entry.unsub?.()
    }
  }

  requestPollInterval(interval: number) {
    if (this.delegate) {
      return this.delegate.requestPollInterval(interval)
    }
    const entry: QueuedInterval = {interval}
    this.intervals.add(entry)
    return () => {
      this.intervals.delete(entry)
      entry.unsub?.()
    }
  }

  resume() {
    this.desiredState = 'active'
    if (this.delegate) {
      this.delegate.resume()
    } else {
      this.ensureLoaded()
    }
  }

  background() {
    this.desiredState = 'background'
    this.delegate?.background()
  }

  suspend() {
    this.desiredState = 'suspended'
    this.delegate?.suspend()
  }

  private ensureLoaded() {
    if (this.delegate || this.loadPromise) return
    this.loadPromise = import('#/state/messages/events/agent')
      .then(mod => {
        this.loadPromise = null
        if (this.desiredState === 'suspended') return
        const bus = new mod.MessagesEventBus({chatClient: this.chatClient})
        this.delegate = bus
        for (const entry of this.listeners) {
          entry.unsub = bus.on(entry.handler, entry.options)
        }
        for (const entry of this.intervals) {
          entry.unsub = bus.requestPollInterval(entry.interval)
        }
        if (this.desiredState === 'background') {
          bus.background()
        }
      })
      .catch(err => {
        this.loadPromise = null
        const exception = err instanceof Error ? err : new Error(String(err))
        for (const entry of this.listeners) {
          entry.handler({
            type: 'error',
            error: {
              code: MessagesEventBusErrorCode.InitFailed,
              exception,
              retry: () => this.resume(),
            },
          })
        }
      })
  }
}

const MessagesEventBusContext =
  createContext<MessagesEventBusInterface | null>(null)
MessagesEventBusContext.displayName = 'MessagesEventBusContext'

export function useMessagesEventBus() {
  const ctx = useContext(MessagesEventBusContext)
  if (!ctx) {
    throw new Error(
      'useMessagesEventBus must be used within a MessagesEventBusProvider',
    )
  }
  return ctx
}

export function MessagesEventBusProvider({
  children,
}: {
  children: React.ReactNode
}) {
  const {currentAccount} = useSession()

  if (!currentAccount) {
    return (
      <MessagesEventBusContext.Provider value={null}>
        {children}
      </MessagesEventBusContext.Provider>
    )
  }

  return (
    <MessagesEventBusProviderInner>{children}</MessagesEventBusProviderInner>
  )
}

export function MessagesEventBusProviderInner({
  children,
}: {
  children: React.ReactNode
}) {
  const chatClient = useChatClient()
  const [bus] = useState(
    () =>
      new LazyMessagesEventBus({
        chatClient,
      }),
  )

  /*
   * The bus outlives the client it was constructed with: replacing the session
   * bundle (account switch, cross-tab token sync, expiry rescue) builds fresh
   * clients over the new session and disposes the old ones, so a bus still
   * holding the previous client would poll through a dead session.
   */
  useEffect(() => {
    bus.updateClient(chatClient)
  }, [bus, chatClient])

  useEffect(() => {
    bus.resume()

    return () => {
      bus.suspend()
    }
  }, [bus])

  useEffect(() => {
    const handleAppStateChange = (nextAppState: string) => {
      if (nextAppState === 'active') {
        bus.resume()
      } else {
        bus.background()
      }
    }

    const sub = AppState.addEventListener('change', handleAppStateChange)

    return () => {
      sub.remove()
    }
  }, [bus])

  return (
    <MessagesEventBusContext.Provider value={bus}>
      {children}
    </MessagesEventBusContext.Provider>
  )
}
