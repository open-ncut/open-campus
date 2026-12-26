import {expect, jest, test} from '@jest/globals'

import {getLocales} from '#/locale/deviceLocales'
import {AppLanguage} from '#/locale/languages'

jest.mock('expo-localization', () => ({
  getLocales: () =>
    ['zh-HK', 'zh-Hant-HK', 'zh-TW', 'zh-Hant', 'zh-CN', 'zh-Hans-HK'].map(
      languageTag => ({languageCode: 'zh', languageTag}),
    ),
}))

test('keeps Hong Kong Chinese distinct from the traditional Chinese fallback', () => {
  expect(getLocales().map(locale => locale.languageTag)).toEqual([
    AppLanguage.zh_HK,
    AppLanguage.zh_HK,
    AppLanguage.zh_TW,
    AppLanguage.zh_TW,
    AppLanguage.zh_CN,
    AppLanguage.zh_CN,
  ])
})
