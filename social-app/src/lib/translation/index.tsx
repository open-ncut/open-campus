import {useCallback, useContext, useMemo, useRef, useState} from 'react'
import {LayoutAnimation, Platform} from 'react-native'
import {useLingui} from '@lingui/react/macro'
import {useFocusEffect} from '@react-navigation/native'

import {CampusXrpcError, useCampusXrpc} from '#/lib/campus-xrpc'
import {logger} from '#/logger'
import {useAnalytics} from '#/analytics'
import {IS_IOS} from '#/env'
import {translateText} from './api'
import {Context} from './context'
import {
  type ContextType,
  type TranslationFunctionParams,
  type TranslationOptions,
  type TranslationState,
} from './types'
import {guessLanguage} from './utils'

export * from './types'
export * from './utils'

/**
 * Unified backend translation hook for Web, iOS, and Android.
 */
export function useTranslate({key}: TranslationOptions) {
  const context = useContext(Context)
  if (!context) {
    throw new Error('useTranslate must be used within a TranslationProvider')
  }

  useFocusEffect(
    useCallback(() => {
      const cleanup = context.acquireTranslation(key)
      return cleanup
    }, [key, context]),
  )

  const translate = useCallback(
    async (params: TranslationFunctionParams) => {
      return context.translate(params, {key})
    },
    [context, key],
  )

  const clearTranslation = useCallback(
    () => context.clearTranslation(key),
    [context, key],
  )

  return useMemo(
    () => ({
      translationState: context.translationState[key] ?? {
        status: 'idle',
      },
      translate,
      clearTranslation,
    }),
    [clearTranslation, context.translationState, key, translate],
  )
}

export function Provider({children}: React.PropsWithChildren<unknown>) {
  const [translationState, setTranslationState] = useState<
    Record<string, TranslationState>
  >({})
  /*
   * Kept in a ref rather than state: every post acquires a key on mount and
   * releases it on unmount, so state here re-rendered this near-root provider
   * for every post that scrolled in or out of the feed.
   */
  const refCounts = useRef(new Map<string, number>())
  const isPruneScheduled = useRef(false)
  const inFlight = useRef(new Map<string, AbortController>())
  const ax = useAnalytics()
  const {client} = useCampusXrpc()
  const {t: l} = useLingui()

  const acquireTranslation = useCallback((key: string) => {
    refCounts.current.set(key, (refCounts.current.get(key) ?? 0) + 1)

    return () => {
      const newCount = (refCounts.current.get(key) ?? 1) - 1
      if (newCount > 0) {
        refCounts.current.set(key, newCount)
        return
      }
      refCounts.current.delete(key)

      /*
       * Wait for the current flush of effects to finish before pruning. A
       * release is often followed by an acquire of the same key in the same
       * flush - going back from a thread to the feed blurs one screen and
       * focuses the other - and the translation has to survive that.
       */
      if (isPruneScheduled.current) return
      isPruneScheduled.current = true
      queueMicrotask(() => {
        isPruneScheduled.current = false
        for (const [k, controller] of inFlight.current.entries()) {
          if (!refCounts.current.has(k)) {
            controller.abort()
            inFlight.current.delete(k)
          }
        }
        /*
         * Drop translations that no mounted post uses anymore. Returning
         * `prev` when there is nothing to drop (the common case) lets React
         * skip the update entirely.
         */
        setTranslationState(prev => {
          const keysToDelete = Object.keys(prev).filter(
            k => !refCounts.current.has(k),
          )
          if (keysToDelete.length === 0) {
            return prev
          }
          const newState = {...prev}
          for (const k of keysToDelete) {
            delete newState[k]
          }
          return newState
        })
      })
    }
  }, [])

  const clearTranslation = useCallback((key: string) => {
    const pending = inFlight.current.get(key)
    if (pending) {
      pending.abort()
      inFlight.current.delete(key)
    }
    if (IS_IOS) {
      LayoutAnimation.configureNext(LayoutAnimation.Presets.easeInEaseOut)
    }
    setTranslationState(prev => {
      if (!(key in prev)) {
        return prev
      }
      const next = {...prev}
      delete next[key]
      return next
    })
  }, [])

  const translate = useCallback<ContextType['translate']>(
    async (
      {
        text,
        expectedTargetLanguage,
        expectedSourceLanguage,
        possibleSourceLanguages,
      },
      {key},
    ) => {
      const prevController = inFlight.current.get(key)
      if (prevController) {
        prevController.abort()
      }
      const controller = new AbortController()
      inFlight.current.set(key, controller)

      ax.metric('translate', {
        os: Platform.OS,
        possibleSourceLanguages,
        expectedTargetLanguage,
        textLength: text.length,
        googleTranslate: false,
      })

      if (IS_IOS) {
        LayoutAnimation.configureNext(LayoutAnimation.Presets.easeInEaseOut)
      }
      setTranslationState(prev => ({
        ...prev,
        [key]: {status: 'loading'},
      }))

      try {
        const result = await translateText(
          client,
          {
            text,
            targetLanguage: expectedTargetLanguage,
            sourceLanguage: expectedSourceLanguage,
          },
          {signal: controller.signal},
        )
        if (
          inFlight.current.get(key) !== controller ||
          controller.signal.aborted
        ) {
          return
        }
        if (!result.translatedText.trim()) {
          throw new Error('Empty translation result')
        }
        const sourceLanguage =
          result.sourceLanguage ?? expectedSourceLanguage ?? guessLanguage(text)
        const targetLanguage = result.targetLanguage || expectedTargetLanguage

        ax.metric('translate:result', {
          success: true,
          os: Platform.OS,
          possibleSourceLanguages,
          expectedSourceLanguage: expectedSourceLanguage ?? null,
          expectedTargetLanguage,
          resultSourceLanguage: sourceLanguage,
          resultTargetLanguage: targetLanguage,
          textLength: text.length,
        })
        if (IS_IOS) {
          LayoutAnimation.configureNext(LayoutAnimation.Presets.easeInEaseOut)
        }
        setTranslationState(prev => ({
          ...prev,
          [key]: {
            status: 'success',
            translatedText: result.translatedText,
            sourceLanguage,
            targetLanguage,
          },
        }))
      } catch (err) {
        if (
          (err instanceof Error && err.name === 'AbortError') ||
          controller.signal.aborted ||
          inFlight.current.get(key) !== controller
        ) {
          return
        }
        logger.warn('Failed to translate text', {safeMessage: err})
        ax.metric('translate:result', {
          success: false,
          os: Platform.OS,
          possibleSourceLanguages,
          expectedSourceLanguage: expectedSourceLanguage ?? null,
          expectedTargetLanguage,
          resultSourceLanguage: null,
          resultTargetLanguage: null,
          textLength: text.length,
        })
        let errorMessage = l`Failed to translate. Please try again.`
        if (err instanceof CampusXrpcError) {
          if (err.code === 'AuthenticationRequired' || err.status === 401) {
            errorMessage = l`Please sign in to translate.`
          } else if (err.code === 'RateLimitExceeded' || err.status === 429) {
            errorMessage = l`Too many translation requests. Please try again in a moment.`
          } else if (err.code === 'ServiceUnavailable' || err.status === 503) {
            errorMessage = l`Translation service is currently unavailable.`
          }
        }
        if (IS_IOS) {
          LayoutAnimation.configureNext(LayoutAnimation.Presets.easeInEaseOut)
        }
        setTranslationState(prev => ({
          ...prev,
          [key]: {status: 'error', message: errorMessage},
        }))
      } finally {
        if (inFlight.current.get(key) === controller) {
          inFlight.current.delete(key)
        }
      }
    },
    [ax, client, l],
  )

  const ctx = useMemo(
    () => ({acquireTranslation, clearTranslation, translate, translationState}),
    [acquireTranslation, clearTranslation, translate, translationState],
  )

  return <Context.Provider value={ctx}>{children}</Context.Provider>
}
