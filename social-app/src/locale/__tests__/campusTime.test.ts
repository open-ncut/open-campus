import {afterEach, describe, expect, it, jest} from '@jest/globals'
import {setupI18n} from '@lingui/core'
import {subDays, subMinutes} from 'date-fns'

import {formatTimeAgo} from '#/lib/hooks/useTimeAgo'
import {messages as en} from '#/locale/locales/en/messages'
import {messages as cn} from '#/locale/locales/zh-CN/messages'
import {messages as hk} from '#/locale/locales/zh-HK/messages'
import {messages as tw} from '#/locale/locales/zh-TW/messages'

const now = new Date('2026-03-12T08:00:00Z')

describe('notification timestamps with the English fallback catalog', () => {
  afterEach(() => {
    jest.restoreAllMocks()
  })

  it.each([
    {locale: 'zh-CN', messages: cn, minutes: '7 分钟前', month: '1 个月前'},
    {locale: 'zh-TW', messages: tw, minutes: '7 分鐘前', month: '1 個月前'},
    {locale: 'zh-HK', messages: hk, minutes: '7 分鐘前', month: '1 個月前'},
    {locale: 'en', messages: en, minutes: '7m ago', month: '1mo ago'},
  ])(
    '$locale shows the time direction once',
    ({locale, messages, minutes, month}) => {
      jest.spyOn(Date, 'now').mockReturnValue(now.getTime())
      const i18n = setupI18n()
      i18n.loadAndActivate({locale, messages: {...en, ...messages}})

      expect(formatTimeAgo(i18n, subMinutes(now, 7).toISOString())).toBe(
        minutes,
      )
      expect(formatTimeAgo(i18n, subDays(now, 30).toISOString())).toBe(month)
      const old = subDays(now, 365)
      expect(formatTimeAgo(i18n, old.toISOString())).toBe(i18n.date(old))
    },
  )
})
