import {lazy, Suspense, useEffect, useState} from 'react'
import {type LayoutChangeEvent, View} from 'react-native'
import {type ViewShotRef} from 'react-native-view-shot'
import {LinearGradient} from 'expo-linear-gradient'
import {RichText as RichTextAPI} from '@bsky/sdk/richtext'

import {resolveLocalAssetUrl} from '#/lib/media/localAsset'
import {useThemePrefs} from '#/state/shell'
import {
  atoms as a,
  Context as AlfContext,
  getAccentThemes,
  useAlf,
} from '#/alf'
import {useThemeName} from '#/alf/util/useColorModeTheme'
import {Image} from '#/components/images/AuthenticatedImage'
import {Embed, PostEmbedViewContext} from '#/components/Post/Embed'
import {RichText} from '#/components/RichText'
import {Text} from '#/components/Typography'
import {useSimpleVerificationState} from '#/components/verification'
import {VerificationCheck} from '#/components/verification/VerificationCheck'
import {IS_WEB} from '#/env'
import {type app} from '#/lexicons'
import {
  getPostMediaUrls,
  getPostRecord,
  getPostShareUrl,
  getShareCardContentMaxHeight,
  SHARE_CARD_WIDTH,
} from './helpers'
import {
  ACTIONBAR_HEIGHT,
  CONTENT_PADDING,
  getShareCardPalette,
  OUTER_PADDING,
  SHARE_CARD_FADE_HEIGHT,
  ShareCardFrame,
  WINDOW_BORDER_WIDTH,
} from './ShareCardFrame'

const LazyViewShot = lazy(() => import('react-native-view-shot'))

const CAPTURE_SCALE = 2

/**
 * Embed owns its image/video loading, so readiness comes from prefetching
 * tracked URLs. This fallback keeps a failed or hanging prefetch from disabling
 * actions forever.
 */
const MEDIA_READY_FALLBACK_TIMEOUT = 8000

export function ShareCard({
  post,
  viewRef,
  shareUrl,
  qrLoading = false,
  onLayout,
  onMediaReady,
}: {
  post: app.bsky.feed.defs.PostView
  viewRef: React.Ref<ViewShotRef>
  /**
   * Real share URL from `createCard`. An empty string renders the QR
   * placeholder; `undefined` falls back to the local demo URL for tests.
   */
  shareUrl?: string
  qrLoading?: boolean
  onLayout?: (height: number) => void
  onMediaReady?: (ready: boolean) => void
}) {
  const alf = useAlf()
  const themeName = useThemeName()
  const {accent} = useThemePrefs()
  const accentThemes = getAccentThemes(accent)
  const activeTheme = accentThemes[themeName]
  const palette = getShareCardPalette(activeTheme)
  const alfValue = {
    ...alf,
    themeName,
    themes: {
      ...alf.themes,
      ...accentThemes,
    },
    theme: activeTheme,
  }

  const [height, setHeight] = useState(0)
  const [contentHeight, setContentHeight] = useState(0)
  const [footerHeight, setFooterHeight] = useState(ACTIONBAR_HEIGHT)
  const [readyKey, setReadyKey] = useState<string | null>(null)

  const contentMaxHeight = getShareCardContentMaxHeight({
    cardPadding: OUTER_PADDING + WINDOW_BORDER_WIDTH + CONTENT_PADDING,
    footerHeight,
    footerMarginTop: 0,
  })
  const contentIsTruncated = contentHeight > contentMaxHeight + 1

  const mediaUrls = getPostMediaUrls(post)
  const mediaKey = `${post.uri}\n${mediaUrls.join('\n')}`
  const mediaReady = mediaUrls.length === 0 || readyKey === mediaKey

  useEffect(() => {
    const urls = getPostMediaUrls(post)
    if (urls.length === 0) return
    let cancelled = false
    const markReady = () => {
      if (!cancelled) setReadyKey(mediaKey)
    }
    const id = setTimeout(markReady, MEDIA_READY_FALLBACK_TIMEOUT)
    void Image.prefetch(urls).then(markReady, markReady)
    return () => {
      cancelled = true
      clearTimeout(id)
    }
  }, [mediaKey, post])

  useEffect(() => {
    onMediaReady?.(mediaReady)
  }, [mediaReady, onMediaReady])

  const handleLayout = (event: LayoutChangeEvent) => {
    const next = event.nativeEvent.layout.height
    setHeight(next)
    onLayout?.(next)
  }

  const qrShareUrl = shareUrl === undefined ? getPostShareUrl(post) : shareUrl
  const avatarUrl = resolveLocalAssetUrl(post.author.avatar)
  const displayName = post.author.displayName || post.author.handle
  const verification = useSimpleVerificationState({profile: post.author})
  const record = getPostRecord(post)
  const richText = record
    ? new RichTextAPI({text: record.text, facets: record.facets})
    : undefined
  const text = richText?.text ?? ''

  const captureOptions = {
    format: 'png' as const,
    quality: 1,
    result: IS_WEB ? ('data-uri' as const) : ('tmpfile' as const),
    ...(height > 0
      ? {
          width: SHARE_CARD_WIDTH * CAPTURE_SCALE,
          height: Math.round(height * CAPTURE_SCALE),
        }
      : {}),
  }

  return (
    <Suspense
      fallback={
        <View
          style={{
            width: SHARE_CARD_WIDTH,
            height: 480,
            backgroundColor: 'transparent',
          }}
        />
      }>
      <LazyViewShot
        ref={viewRef}
        options={captureOptions}
        onLayout={handleLayout}>
        <AlfContext.Provider value={alfValue}>
          <ShareCardFrame
            palette={palette}
            cardWidth={SHARE_CARD_WIDTH}
            qrShareUrl={qrShareUrl}
            qrLoading={qrLoading}
            onFooterLayout={event =>
              setFooterHeight(event.nativeEvent.layout.height)
            }>
            <View style={{maxHeight: contentMaxHeight, overflow: 'hidden'}}>
              <View
                onLayout={event =>
                  setContentHeight(event.nativeEvent.layout.height)
                }
                pointerEvents="none">
                <View
                  style={[
                    a.flex_row,
                    a.align_center,
                    {gap: 12, marginBottom: 16},
                  ]}>
                  <View
                    style={{
                      width: 44,
                      height: 44,
                      borderRadius: 22,
                      overflow: 'hidden',
                      backgroundColor: palette.softBg,
                    }}>
                    {avatarUrl ? (
                      <Image
                        source={{uri: avatarUrl}}
                        contentFit="cover"
                        transition={0}
                        cachePolicy="memory-disk"
                        accessibilityLabel={displayName}
                        accessibilityHint=""
                        accessibilityIgnoresInvertColors
                        style={{width: 44, height: 44}}
                      />
                    ) : (
                      <View style={[a.flex_1, a.align_center, a.justify_center]}>
                        <Text
                          style={[
                            a.text_lg,
                            a.font_semi_bold,
                            {color: palette.muted},
                          ]}
                          maxFontSizeMultiplier={1.2}>
                          {displayName.slice(0, 1)}
                        </Text>
                      </View>
                    )}
                  </View>
                  <View style={[a.flex_1, {gap: 1}]}>
                    <View style={[a.flex_row, a.align_center, a.gap_xs]}>
                      <Text
                        emoji
                        numberOfLines={1}
                        style={[
                          a.flex_shrink,
                          a.text_lg,
                          a.font_semi_bold,
                          {color: palette.ink},
                        ]}
                        maxFontSizeMultiplier={1.2}>
                        {displayName}
                      </Text>
                      {verification.showBadge ? (
                        <VerificationCheck
                          verifier={verification.role === 'verifier'}
                          width={16}
                        />
                      ) : null}
                    </View>
                    <Text
                      numberOfLines={1}
                      style={[a.text_xs, {color: palette.muted}]}
                      maxFontSizeMultiplier={1.2}>
                      @{post.author.handle}
                    </Text>
                  </View>
                </View>

                {richText && text ? (
                  <View
                    style={[
                      a.rounded_xs,
                      {
                        padding: 20,
                        borderWidth: 1,
                        borderColor: palette.softBorder,
                        backgroundColor: palette.softBg,
                      },
                    ]}>
                    <RichText
                      enableTags
                      testID="postText"
                      value={richText}
                      style={[a.flex_1, a.text_md]}
                      authorHandle={post.author.handle}
                      shouldProxyLinks={true}
                    />
                  </View>
                ) : null}

                {post.embed ? (
                  <View style={{marginTop: text ? 20 : 0}} pointerEvents="none">
                    <Embed
                      embed={post.embed}
                      post={post}
                      viewContext={PostEmbedViewContext.ShareCard}
                    />
                  </View>
                ) : null}
              </View>
              {contentIsTruncated ? (
                <LinearGradient
                  colors={[palette.fadeStart, palette.cardBg]}
                  start={{x: 0.5, y: 0}}
                  end={{x: 0.5, y: 1}}
                  pointerEvents="none"
                  style={{
                    position: 'absolute',
                    left: 0,
                    right: 0,
                    bottom: 0,
                    height: Math.min(SHARE_CARD_FADE_HEIGHT, contentMaxHeight),
                  }}
                />
              ) : null}
            </View>
          </ShareCardFrame>
        </AlfContext.Provider>
      </LazyViewShot>
    </Suspense>
  )
}
