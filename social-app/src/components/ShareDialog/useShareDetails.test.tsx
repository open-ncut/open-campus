import {beforeEach, expect, it, jest} from '@jest/globals'
import {setupI18n} from '@lingui/core'
import {I18nProvider} from '@lingui/react'
import {renderHook} from '@testing-library/react-native'

import {useShareDetails} from './useShareDetails'

let mockOpenCampusClosed = true

jest.mock('#/env', () => ({
  get OPEN_CAMPUS_CLOSED() {
    return mockOpenCampusClosed
  },
}))

const i18n = setupI18n({locale: 'en', messages: {en: {}}})
const author = {handle: 'alice.campus.local'} as const
const restricted: Parameters<typeof useShareDetails>[1] = {
  ...author,
  labels: [
    {
      val: '!no-unauthenticated',
      src: 'did:plc:alice',
      uri: 'at://did:plc:alice',
      cts: '2026-01-01T00:00:00.000Z',
    },
  ],
}

beforeEach(() => {
  mockOpenCampusClosed = true
})

function details(...args: Parameters<typeof useShareDetails>) {
  return renderHook(() => useShareDetails(...args), {
    wrapper: ({children}) => (
      <I18nProvider i18n={i18n}>{children}</I18nProvider>
    ),
  }).result.current
}

it.each(['post', 'profile'] as const)(
  'warns about campus sign-in without hiding apps for an ordinary %s',
  type => {
    expect(details(type, author)).toEqual({
      title:
        type === 'post'
          ? 'Post by @alice.campus.local on Open Campus'
          : '@alice.campus.local on Open Campus',
      loggedInOnlyNotice: `Recipients must sign in to Open Campus to view this ${type}.`,
      hasAudienceRestriction: false,
    })
    expect(details(type, restricted).hasAudienceRestriction).toBe(true)
  },
)

it('keeps app sharing and the sign-in notice for your own profile', () => {
  expect(details('profile', restricted, true)).toMatchObject({
    loggedInOnlyNotice: expect.stringContaining('sign in to Open Campus'),
    hasAudienceRestriction: false,
  })
})

it.each(['post', 'profile'] as const)(
  'only warns for restricted %ss when OPEN_CAMPUS_CLOSED is false',
  type => {
    mockOpenCampusClosed = false

    expect(details(type, author)).toEqual({
      title:
        type === 'post'
          ? 'Post by @alice.campus.local on Open Campus'
          : '@alice.campus.local on Open Campus',
      loggedInOnlyNotice: undefined,
      hasAudienceRestriction: false,
    })

    expect(details(type, restricted)).toEqual({
      title:
        type === 'post'
          ? 'Post by @alice.campus.local on Open Campus'
          : '@alice.campus.local on Open Campus',
      loggedInOnlyNotice: `This ${type} is only visible to logged-in users.`,
      hasAudienceRestriction: true,
    })
  },
)

it('omits the logged-in notice for your own restricted profile when OPEN_CAMPUS_CLOSED is false', () => {
  mockOpenCampusClosed = false

  expect(details('profile', restricted, true)).toEqual({
    title: '@alice.campus.local on Open Campus',
    loggedInOnlyNotice: undefined,
    hasAudienceRestriction: false,
  })
})
