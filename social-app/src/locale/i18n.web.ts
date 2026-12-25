import {useEffect, useState} from 'react'
import {i18n, type Messages} from '@lingui/core'
import {type Locale} from 'date-fns/locale'
import {enUS as defaultLocale} from 'date-fns/locale/en-US'

import {sanitizeAppLanguageSetting} from '#/locale/helpers'
import {AppLanguage} from '#/locale/languages'
import {useLanguagePrefs} from '#/state/preferences'

let activeLocale: AppLanguage | undefined
let activeLocaleResult: Locale = defaultLocale
let inflightLocale: AppLanguage | undefined
let inflightPromise: Promise<Locale> | undefined

/**
 * We do a dynamic import of just the catalog that we need
 */
export async function dynamicActivate(locale: AppLanguage) {
  if (activeLocale === locale && i18n.locale === String(locale)) {
    return activeLocaleResult
  }
  if (inflightLocale === locale && inflightPromise) {
    return inflightPromise
  }

  const p = (async () => {
    let messages: Messages
    let dateLocale: Locale = defaultLocale
    // Start loading the English fallback catalog in parallel with the active
    // locale to avoid a sequential round-trip before i18n activation.
    const enPromise = import('./locales/en/messages').then(m => m.messages)

    switch (locale) {
      case AppLanguage.de: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/de/messages`).then(m => m.messages),
          import('date-fns/locale/de').then(m => m.de),
        ])
        break
      }
      case AppLanguage.es: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/es/messages`).then(m => m.messages),
          import('date-fns/locale/es').then(m => m.es),
        ])
        break
      }
      case AppLanguage.fr: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/fr/messages`).then(m => m.messages),
          import('date-fns/locale/fr').then(m => m.fr),
        ])
        break
      }
      case AppLanguage.it: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/it/messages`).then(m => m.messages),
          import('date-fns/locale/it').then(m => m.it),
        ])
        break
      }
      case AppLanguage.ja: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/ja/messages`).then(m => m.messages),
          import('date-fns/locale/ja').then(m => m.ja),
        ])
        break
      }
      case AppLanguage.ko: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/ko/messages`).then(m => m.messages),
          import('date-fns/locale/ko').then(m => m.ko),
        ])
        break
      }
      case AppLanguage.pt_BR: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/pt-BR/messages`).then(m => m.messages),
          import('date-fns/locale/pt-BR').then(m => m.ptBR),
        ])
        break
      }
      case AppLanguage.ru: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/ru/messages`).then(m => m.messages),
          import('date-fns/locale/ru').then(m => m.ru),
        ])
        break
      }
      case AppLanguage.zh_CN: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/zh-CN/messages`).then(m => m.messages),
          import('date-fns/locale/zh-CN').then(m => m.zhCN),
        ])
        break
      }
      case AppLanguage.zh_HK: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/zh-HK/messages`).then(m => m.messages),
          import('date-fns/locale/zh-HK').then(m => m.zhHK),
        ])
        break
      }
      case AppLanguage.zh_TW: {
        ;[messages, dateLocale] = await Promise.all([
          import(`./locales/zh-TW/messages`).then(m => m.messages),
          import('date-fns/locale/zh-TW').then(m => m.zhTW),
        ])
        break
      }
      default: {
        messages = await enPromise
        break
      }
    }

    // Fall back to the English catalog for strings not yet translated in the
    // active locale, instead of rendering the message id (a hash in production).
    const enMessages = await enPromise
    i18n.load(
      locale,
      messages === enMessages ? enMessages : {...enMessages, ...messages},
    )
    if (i18n.locale !== String(locale)) {
      i18n.activate(locale)
    }

    activeLocale = locale
    activeLocaleResult = dateLocale

    return dateLocale
  })()

  inflightLocale = locale
  inflightPromise = p

  try {
    return await p
  } finally {
    if (inflightPromise === p) {
      inflightPromise = undefined
      inflightLocale = undefined
    }
  }
}

export function useLocaleLanguage() {
  const {appLanguage} = useLanguagePrefs()
  const [dateLocale, setDateLocale] = useState(defaultLocale)

  useEffect(() => {
    const sanitizedLanguage = sanitizeAppLanguageSetting(appLanguage)

    document.documentElement.lang = sanitizedLanguage
    void dynamicActivate(sanitizedLanguage).then(locale => {
      setDateLocale(locale)
    })
  }, [appLanguage])

  return dateLocale
}
