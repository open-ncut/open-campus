import {defineConfig} from '@lingui/cli'

export default defineConfig({
  sourceLocale: 'en',
  locales: [
    'en',
    'de',
    'es',
    'fr',
    'it',
    'ja',
    'ko',
    'pt-BR',
    'ru',
    'zh-CN',
    'zh-HK',
    'zh-TW',
  ],
  catalogs: [
    {
      path: '<rootDir>/src/locale/locales/{locale}/messages',
      include: ['src'],
    },
  ],
  compileNamespace: 'ts',
})
