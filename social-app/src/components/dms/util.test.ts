import {type app} from '#/lexicons'
import {canBeAddedToGroup, canBeMessaged, resolveChatSettings} from './util'

jest.mock('#/alf', () => ({platform: () => '85%'}))

const stranger: app.bsky.actor.defs.ProfileViewBasic = {
  did: 'did:web:recipient.test',
  handle: 'recipient.test',
}
const followedBy = 'at://did:web:recipient.test/app.bsky.graph.follow/self'

it('allows DMs by default but still requires a follow for group invites', () => {
  expect(canBeMessaged(stranger)).toBe(true)
  expect(canBeAddedToGroup(stranger)).toBe(false)
  expect(canBeAddedToGroup({...stranger, viewer: {followedBy}})).toBe(true)
  expect(resolveChatSettings()).toEqual({
    allowIncoming: 'all',
    allowGroupInvites: 'following',
  })
})

it.each([
  ['all', true, true],
  ['following', false, true],
  ['none', false, false],
  ['unknown', false, false],
] as const)(
  'honors saved %s and legacy group inheritance',
  (allowIncoming, other, followed) => {
    const profile = {...stranger, associated: {chat: {allowIncoming}}}
    for (const allowed of [canBeMessaged, canBeAddedToGroup]) {
      expect(allowed(profile)).toBe(other)
      expect(allowed({...profile, viewer: {followedBy}})).toBe(followed)
    }
  },
)

it('keeps the other permission when changing just one setting', () => {
  expect(resolveChatSettings(undefined, {allowGroupInvites: 'none'})).toEqual({
    allowIncoming: 'all',
    allowGroupInvites: 'none',
  })
  expect(
    resolveChatSettings({allowIncoming: 'following'}, {allowIncoming: 'all'}),
  ).toEqual({
    allowIncoming: 'all',
    allowGroupInvites: 'following',
  })
  const chat = {allowIncoming: 'none', allowGroupInvites: 'all'}
  const profile = {...stranger, associated: {chat}}
  expect(canBeMessaged(profile)).toBe(false)
  expect(canBeAddedToGroup(profile)).toBe(true)
  expect(resolveChatSettings(chat, {allowGroupInvites: 'none'})).toEqual({
    allowIncoming: 'none',
    allowGroupInvites: 'none',
  })
})

it('keeps blocked accounts ineligible even without a declaration', () => {
  const blocked = {...stranger, viewer: {blockedBy: true, followedBy}} as const
  expect(canBeMessaged(blocked)).toBe(false)
  expect(canBeAddedToGroup(blocked)).toBe(false)
})
