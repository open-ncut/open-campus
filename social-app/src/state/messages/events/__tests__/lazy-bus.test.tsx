import {type Client} from '@atproto/lex'
import {afterEach, beforeEach, describe, expect, it, jest} from '@jest/globals'

jest.mock('#/state/session', () => ({
  useChatClient: jest.fn(),
  useSession: jest.fn(() => ({currentAccount: undefined})),
}))

import {LazyMessagesEventBus} from '#/state/messages/events'
import {type MessagesEventBusEvent} from '#/state/messages/events/types'
import {type chat} from '#/lexicons'
import {main as chatBskyConvoGetLog} from '#/lexicons/chat/bsky/convo/getLog'

type Log = chat.bsky.convo.getLog.$OutputBody['logs'][number]

function rev(n: number) {
  return n.toString().padStart(13, '0')
}

function createFakeChatService() {
  let head = 0
  const calls: {cursor?: string}[] = []

  const call = jest.fn((method: unknown, params: {cursor?: string}) =>
    Promise.resolve().then(() => {
      if (method !== chatBskyConvoGetLog) {
        throw new Error('unexpected method')
      }
      calls.push(params)
      if (!params.cursor) {
        return {cursor: rev(head), logs: []}
      }
      const from = Number(params.cursor) + 1
      const logs: Log[] = []
      for (let n = from; n <= head; n++) {
        logs.push({
          $type: 'chat.bsky.convo.defs#logReadMessage',
          rev: rev(n),
          convoId: 'convo',
        } as unknown as Log)
      }
      return {cursor: head >= from ? rev(head) : params.cursor, logs}
    }),
  )

  return {
    client: {call} as unknown as Client,
    calls,
    append(count: number) {
      head += count
    },
  }
}

describe(`#/state/messages/events LazyMessagesEventBus`, () => {
  beforeEach(() => {
    jest.useFakeTimers()
  })

  afterEach(() => {
    jest.useRealTimers()
  })

  it(`replays queued listeners and poll intervals once resumed`, async () => {
    const service = createFakeChatService()
    const bus = new LazyMessagesEventBus({chatClient: service.client})

    const events: MessagesEventBusEvent[] = []
    const unsubListener = bus.on(event => events.push(event), {})
    const unsubInterval = bus.requestPollInterval(1_000)

    // No network calls before resume()
    await jest.advanceTimersByTimeAsync(5_000)
    expect(service.calls).toHaveLength(0)

    bus.resume()
    await jest.advanceTimersByTimeAsync(0)

    expect(events.map(e => e.type)).toEqual(['connect'])
    expect(bus.getLatestRev()).toBe(rev(0))

    // Polls at the queued 1_000ms interval instead of the default 10_000ms
    events.length = 0
    service.append(2)
    await jest.advanceTimersByTimeAsync(1_000)

    expect(events).toHaveLength(1)
    expect(events[0].type).toBe('logs')
    if (events[0].type === 'logs') {
      expect(events[0].logs).toHaveLength(2)
    }

    // Unsubscribing cleans up delegate listener & interval
    unsubListener()
    unsubInterval()
    events.length = 0
    service.append(1)
    await jest.advanceTimersByTimeAsync(1_000)
    expect(events).toHaveLength(0)

    bus.suspend()
  })

  it(`uses the client passed to updateClient() before load`, async () => {
    const oldService = createFakeChatService()
    const newService = createFakeChatService()
    const bus = new LazyMessagesEventBus({chatClient: oldService.client})

    bus.updateClient(newService.client)
    bus.resume()
    await jest.advanceTimersByTimeAsync(0)

    expect(oldService.calls).toHaveLength(0)
    expect(newService.calls.length).toBeGreaterThan(0)

    bus.suspend()
  })

  it(`handles StrictMode resume() -> suspend() -> resume() cleanly`, async () => {
    const service = createFakeChatService()
    const bus = new LazyMessagesEventBus({chatClient: service.client})
    const events: MessagesEventBusEvent[] = []
    bus.on(event => events.push(event), {})

    // Simulate React StrictMode mount -> cleanup -> remount before dynamic import resolves
    bus.resume()
    bus.suspend()
    bus.resume()

    await jest.advanceTimersByTimeAsync(0)

    expect(events.map(e => e.type)).toEqual(['connect'])
    // Only one delegate should have been initialized (init call + first poll)
    const initCalls = service.calls.filter(c => c.cursor === undefined)
    expect(initCalls).toHaveLength(1)

    bus.suspend()
  })
})
