import {act, renderHook} from '@testing-library/react-native'

import {type ConvoItem} from '#/state/messages/convo/types'
import {type chat} from '#/lexicons'
import {MessageRepliesProvider, useMessageReplies} from './MessageReplies'

let mockItems: ConvoItem[]
jest.mock('#/state/messages/convo', () => ({
  useConvoActive: () => ({items: mockItems}),
}))

const original: chat.bsky.convo.defs.MessageView = {
  id: '1',
  rev: '1',
  text: 'Original message',
  sentAt: '2026-01-01T00:00:00.000Z',
  sender: {did: 'did:plc:sender'},
}
const target: ConvoItem = {type: 'message', key: '1', message: original}
const other: ConvoItem = {
  type: 'message',
  key: '2',
  message: {...original, id: '2', text: 'Another message'},
}

function stageReply() {
  mockItems = [target, other]
  const hook = renderHook(useMessageReplies, {
    wrapper: ({children}) => (
      <MessageRepliesProvider scrollToMessage={() => false}>
        {children}
      </MessageRepliesProvider>
    ),
  })
  act(() => hook.result.current.setReply(original))
  expect(hook.result.current.replyTo).toEqual(original)
  return hook
}

it('hides the staged reply on deletion and restores it on rollback', () => {
  const {result, rerender} = stageReply()
  mockItems = [target]
  rerender(undefined)
  expect(result.current.replyTo).toEqual(original)

  mockItems = []
  rerender(undefined)
  expect(result.current.replyTo).toBeNull()

  mockItems = [target]
  rerender(undefined)
  expect(result.current.replyTo).toEqual(original)
})

it('drops the original when resynced history contains a deletion marker', () => {
  const {result, rerender} = stageReply()
  const {id, sender, sentAt} = original
  mockItems = [
    {type: 'deleted-message', key: id, message: {id, rev: '3', sender, sentAt}},
    other,
  ]
  rerender(undefined)
  expect(result.current.replyTo).toBeNull()
})
