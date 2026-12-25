import {lazy, type ReactNode, Suspense, useState} from 'react'
import {type StyleProp, type TextStyle, View} from 'react-native'

import {type TranslationFunctionParams, useTranslate} from '#/lib/translation'
import {getPostLanguageTags, isPostInLanguage} from '#/locale/helpers'
import {useLanguagePrefs} from '#/state/preferences'
import {atoms as a, flatten, useTheme} from '#/alf'
import {Text} from '#/components/Typography'
import {type app} from '#/lexicons'
import {main as appBskyFeedPost} from '#/lexicons/app/bsky/feed/post'
import * as bsky from '#/types/bsky'
import {TranslationRating} from './TranslationRating'

const TranslationErrorRow = lazy(() =>
  import('./TranslationHeader').then(m => ({default: m.TranslationErrorRow})),
)
const TranslationIdleHeader = lazy(() =>
  import('./TranslationHeader').then(m => ({default: m.TranslationIdleHeader})),
)
const TranslationLoadingHeader = lazy(() =>
  import('./TranslationHeader').then(m => ({
    default: m.TranslationLoadingHeader,
  })),
)
const TranslationSuccessHeader = lazy(() =>
  import('./TranslationHeader').then(m => ({
    default: m.TranslationSuccessHeader,
  })),
)

export type TranslatedPostProps = {
  /**
   * Original post text (including show-more controls and post numbering).
   * It stays visible until a translation succeeds, then is replaced by the
   * translated text, matching X's inline translation flow.
   */
  children?: ReactNode
  /**
   * Hide the initial "Show translation" row on surfaces where translation is
   * only triggered from the post overflow menu. An active translation still
   * shows its header and feedback row.
   */
  hideTranslateLink?: boolean
  post: app.bsky.feed.defs.PostView
  postTextStyle?: StyleProp<TextStyle>
}

/**
 * Renders X-style inline post translation around the post's original text.
 * The translation row sits above the body, succeeds by swapping in the
 * translated copy, and ends with a "Rate this translation" feedback row.
 */
export function TranslatedPost({
  children,
  hideTranslateLink = false,
  post,
  postTextStyle = a.text_md,
}: TranslatedPostProps) {
  const langPrefs = useLanguagePrefs()
  const {clearTranslation, translate, translationState} = useTranslate({
    key: post.uri,
  })
  const [targetLanguage, setTargetLanguage] = useState<string | null>(null)

  const record = bsky.isType(appBskyFeedPost, post.record)
    ? post.record
    : undefined
  const initialTranslationParams: TranslationFunctionParams = {
    text: record?.text || '',
    expectedTargetLanguage: langPrefs.primaryLanguage,
    possibleSourceLanguages: getPostLanguageTags(post),
  }
  const needsTranslation =
    !hideTranslateLink &&
    Boolean(record?.text.trim()) &&
    !isPostInLanguage(post, [langPrefs.primaryLanguage])

  function translatePost(language: string) {
    if (!record?.text.trim()) return
    setTargetLanguage(language)
    void translate({
      ...initialTranslationParams,
      expectedTargetLanguage: language,
    })
  }

  function handleShowTranslation() {
    setTargetLanguage(null)
    void translate(initialTranslationParams)
  }

  function handleShowOriginal() {
    setTargetLanguage(null)
    clearTranslation()
  }

  function handleRetry() {
    if (targetLanguage) {
      translatePost(targetLanguage)
    } else {
      void translate(initialTranslationParams)
    }
  }

  if (translationState.status === 'loading') {
    return (
      <>
        <Suspense fallback={null}>
          <TranslationLoadingHeader />
        </Suspense>
        {children}
      </>
    )
  }

  if (translationState.status === 'success') {
    const activeTargetLanguage =
      translationState.targetLanguage ||
      targetLanguage ||
      langPrefs.primaryLanguage
    return (
      <>
        <Suspense fallback={null}>
          <TranslationSuccessHeader
            sourceLanguage={translationState.sourceLanguage ?? null}
            onShowOriginal={handleShowOriginal}
            onSelectLanguage={translatePost}
            targetLanguage={activeTargetLanguage}
          />
        </Suspense>
        <TranslatedPostBody
          testID="translatedPostText"
          postTextStyle={postTextStyle}
          text={translationState.translatedText}
        />
        <TranslationRating
          key={`${translationState.translatedText}|${activeTargetLanguage}`}
          sourceLanguage={translationState.sourceLanguage ?? null}
          targetLanguage={activeTargetLanguage}
          possibleSourceLanguages={
            initialTranslationParams.possibleSourceLanguages
          }
          hasEmbed={Boolean(post.embed)}
        />
      </>
    )
  }

  if (translationState.status === 'error') {
    return (
      <>
        <Suspense fallback={null}>
          <TranslationErrorRow
            message={translationState.message}
            onRetry={handleRetry}
            onDismiss={handleShowOriginal}
          />
        </Suspense>
        {children}
      </>
    )
  }

  return (
    <>
      {needsTranslation ? (
        <Suspense fallback={null}>
          <TranslationIdleHeader
            onTranslate={handleShowTranslation}
            onSelectLanguage={translatePost}
            targetLanguage={targetLanguage ?? langPrefs.primaryLanguage}
          />
        </Suspense>
      ) : null}
      {children}
    </>
  )
}

/**
 * Translated body text. Uses X's comfortable reading leading (about 1.42x the
 * surrounding post font size) while keeping the post's own font size.
 */
export function TranslatedPostBody({
  postTextStyle,
  testID,
  text,
}: {
  postTextStyle?: StyleProp<TextStyle>
  testID?: string
  text: string
}) {
  const t = useTheme()
  const flattenedStyle = flatten(postTextStyle)
  const fontSize =
    typeof flattenedStyle.fontSize === 'number' ? flattenedStyle.fontSize : 15
  const lineHeight =
    typeof flattenedStyle.lineHeight === 'number'
      ? flattenedStyle.lineHeight
      : Math.round(fontSize * 1.42)

  return (
    <View testID={testID}>
      <Text
        emoji
        selectable
        testID="postText"
        style={[postTextStyle, t.atoms.text, {lineHeight}]}>
        {text}
      </Text>
    </View>
  )
}
