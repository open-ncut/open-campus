export type TranslationState =
  | {status: 'idle'}
  | {status: 'loading'}
  | {
      status: 'success'
      translatedText: string
      sourceLanguage: string | null
      targetLanguage: string
    }
  | {
      status: 'error'
      message: string
    }

export type TranslationFunctionParams = {
  /**
   * The text to be translated.
   */
  text: string
  /**
   * The language to translate the text into.
   */
  expectedTargetLanguage: string
  /**
   * We auto-detect the source language by default, but the user has the option
   * to specify a source language if they want to. If this value is present, it
   * means the user selected a source language, or we were certain of the
   * source language and want to specify it explicitly.
   */
  expectedSourceLanguage?: string
  /**
   * The languages the content might be in, such as the user-supplied
   * language codes on posts. Currently only available on posts.
   */
  possibleSourceLanguages?: string[]
}

export type TranslationOptions = {
  /**
   * A unique key to identify this translation instance e.g. the post URI
   */
  key: string
}

export type TranslationFunction = (
  params: TranslationFunctionParams,
) => Promise<void>

export type ContextType = {
  translationState: Record<string, TranslationState>
  translate: (
    params: TranslationFunctionParams,
    options: TranslationOptions,
  ) => Promise<void>
  clearTranslation: (key: string) => void
  acquireTranslation: (key: string) => () => void
}
