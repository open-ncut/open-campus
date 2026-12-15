// Don't remove -force from these because detection is VERY slow on low-end Android.
// https://github.com/formatjs/formatjs/issues/4463#issuecomment-2176070577
import '@formatjs/intl-locale/polyfill-force.js'
import '@formatjs/intl-pluralrules/polyfill-force.js'
import '@formatjs/intl-numberformat/polyfill-force.js'
import '@formatjs/intl-displaynames/polyfill-force.js'
import '@formatjs/intl-pluralrules/locale-data/en.js'
import '@formatjs/intl-numberformat/locale-data/en.js'
import '@formatjs/intl-displaynames/locale-data/en.js'

import {useEffect, useState} from 'react'
import {i18n, type Messages} from '@lingui/core'
import {enUS as defaultLocale} from 'date-fns/locale/en-US'

import {sanitizeAppLanguageSetting} from '#/locale/helpers'
import {AppLanguage} from '#/locale/languages'
import {messages as messagesDe} from '#/locale/locales/de/messages'
import {messages as messagesEn} from '#/locale/locales/en/messages'
import {messages as messagesEs} from '#/locale/locales/es/messages'
import {messages as messagesFr} from '#/locale/locales/fr/messages'
import {messages as messagesIt} from '#/locale/locales/it/messages'
import {messages as messagesJa} from '#/locale/locales/ja/messages'
import {messages as messagesKo} from '#/locale/locales/ko/messages'
import {messages as messagesPt_BR} from '#/locale/locales/pt-BR/messages'
import {messages as messagesRu} from '#/locale/locales/ru/messages'
import {messages as messagesZh_CN} from '#/locale/locales/zh-CN/messages'
import {messages as messagesZh_HK} from '#/locale/locales/zh-HK/messages'
import {messages as messagesZh_TW} from '#/locale/locales/zh-TW/messages'
import {useLanguagePrefs} from '#/state/preferences'

function activate(locale: AppLanguage, messages: Messages) {
  // Fall back to the English catalog for strings not yet translated in the
  // active locale, instead of rendering the message id (a hash in production).
  i18n.loadAndActivate({locale, messages: {...messagesEn, ...messages}})
}

export async function dynamicActivate(locale: AppLanguage) {
  switch (locale) {
    case AppLanguage.de: {
      activate(locale, messagesDe)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/de').then(m => m.de),
        import('@formatjs/intl-pluralrules/locale-data/de.js'),
        import('@formatjs/intl-numberformat/locale-data/de.js'),
        import('@formatjs/intl-displaynames/locale-data/de.js'),
      ])
      return dateLocale
    }
    case AppLanguage.es: {
      activate(locale, messagesEs)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/es').then(m => m.es),
        import('@formatjs/intl-pluralrules/locale-data/es.js'),
        import('@formatjs/intl-numberformat/locale-data/es.js'),
        import('@formatjs/intl-displaynames/locale-data/es.js'),
      ])
      return dateLocale
    }
    case AppLanguage.fr: {
      activate(locale, messagesFr)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/fr').then(m => m.fr),
        import('@formatjs/intl-pluralrules/locale-data/fr.js'),
        import('@formatjs/intl-numberformat/locale-data/fr.js'),
        import('@formatjs/intl-displaynames/locale-data/fr.js'),
      ])
      return dateLocale
    }
    case AppLanguage.it: {
      activate(locale, messagesIt)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/it').then(m => m.it),
        import('@formatjs/intl-pluralrules/locale-data/it.js'),
        import('@formatjs/intl-numberformat/locale-data/it.js'),
        import('@formatjs/intl-displaynames/locale-data/it.js'),
      ])
      return dateLocale
    }
    case AppLanguage.ja: {
      activate(locale, messagesJa)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/ja').then(m => m.ja),
        import('@formatjs/intl-pluralrules/locale-data/ja.js'),
        import('@formatjs/intl-numberformat/locale-data/ja.js'),
        import('@formatjs/intl-displaynames/locale-data/ja.js'),
      ])
      return dateLocale
    }
    case AppLanguage.ko: {
      activate(locale, messagesKo)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/ko').then(m => m.ko),
        import('@formatjs/intl-pluralrules/locale-data/ko.js'),
        import('@formatjs/intl-numberformat/locale-data/ko.js'),
        import('@formatjs/intl-displaynames/locale-data/ko.js'),
      ])
      return dateLocale
    }
    case AppLanguage.pt_BR: {
      activate(locale, messagesPt_BR)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/pt-BR').then(m => m.ptBR),
        import('@formatjs/intl-pluralrules/locale-data/pt.js'),
        import('@formatjs/intl-numberformat/locale-data/pt.js'),
        import('@formatjs/intl-displaynames/locale-data/pt.js'),
      ])
      return dateLocale
    }
    case AppLanguage.ru: {
      activate(locale, messagesRu)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/ru').then(m => m.ru),
        import('@formatjs/intl-pluralrules/locale-data/ru.js'),
        import('@formatjs/intl-numberformat/locale-data/ru.js'),
        import('@formatjs/intl-displaynames/locale-data/ru.js'),
      ])
      return dateLocale
    }
    case AppLanguage.zh_CN: {
      activate(locale, messagesZh_CN)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/zh-CN').then(m => m.zhCN),
        import('@formatjs/intl-pluralrules/locale-data/zh.js'),
        import('@formatjs/intl-numberformat/locale-data/zh.js'),
        import('@formatjs/intl-displaynames/locale-data/zh.js'),
      ])
      return dateLocale
    }
    case AppLanguage.zh_HK: {
      activate(locale, messagesZh_HK)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/zh-HK').then(m => m.zhHK),
        import('@formatjs/intl-pluralrules/locale-data/zh.js'),
        import('@formatjs/intl-numberformat/locale-data/yue-Hant.js'),
        import('@formatjs/intl-displaynames/locale-data/yue-Hant.js'),
      ])
      return dateLocale
    }
    case AppLanguage.zh_TW: {
      activate(locale, messagesZh_TW)
      const [dateLocale] = await Promise.all([
        import('date-fns/locale/zh-TW').then(m => m.zhTW),
        import('@formatjs/intl-pluralrules/locale-data/zh.js'),
        import('@formatjs/intl-numberformat/locale-data/zh-Hant.js'),
        import('@formatjs/intl-displaynames/locale-data/zh-Hant.js'),
      ])
      return dateLocale
    }
    default: {
      activate(locale, messagesEn)
      return defaultLocale
    }
  }
}

export function useLocaleLanguage() {
  const {appLanguage} = useLanguagePrefs()
  const [dateLocale, setDateLocale] = useState(defaultLocale)

  useEffect(() => {
    void dynamicActivate(sanitizeAppLanguageSetting(appLanguage)).then(
      locale => {
        setDateLocale(locale ?? defaultLocale)
      },
    )
  }, [appLanguage])

  return dateLocale
}
