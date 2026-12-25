import {useEffect, useRef, useState} from 'react'
import {type LayoutChangeEvent, useWindowDimensions, View} from 'react-native'
import {type ViewShotRef} from 'react-native-view-shot'
import * as Sharing from 'expo-sharing'
import {utils as alfUtils} from '@bsky.app/alf'
import {Trans, useLingui} from '@lingui/react/macro'

import {useCampusXrpc} from '#/lib/campus-xrpc'
import {useHaptics} from '#/lib/haptics'
import {Asset, requestPermissionsAsync} from '#/lib/media/media-library'
import {toShareUrl} from '#/lib/strings/url-helpers'
import {logger} from '#/logger'
import {useRequireAuth} from '#/state/session'
import {atoms as a, native, select, useTheme, web} from '#/alf'
import * as Dialog from '#/components/Dialog'
import {type DialogControlProps} from '#/components/Dialog'
import {Image} from '#/components/images/AuthenticatedImage'
import {Loader} from '#/components/Loader'
import * as Toast from '#/components/Toast'
import {Text} from '#/components/Typography'
import {IS_WEB} from '#/env'
import {useCopyToClipboard} from '#/features/shared/useCopyToClipboard'
import {type app} from '#/lexicons'
import {getPostMediaUrls, getPostRkey, SHARE_CARD_WIDTH} from './helpers'
import {useCreateShareCardQuery} from './queries'
import {ShareCard} from './ShareCard'
import {
  type ShareCardBusyAction,
  ShareCardDialogFooter,
} from './ShareCardDialogFooter'

const HEADER_MIN_HEIGHT = 56
const PLACEHOLDER_CARD_HEIGHT = 360
const COPY_FEEDBACK_MS = 1600

export function ShareCardDialog({
  control,
  post,
}: {
  control: DialogControlProps
  post: app.bsky.feed.defs.PostView
}) {
  const imageUrls = getPostMediaUrls(post)
  const [hasOpened, setHasOpened] = useState(false)

  return (
    <Dialog.Outer
      control={control}
      testID="shareCardDialog"
      onOpen={() => {
        setHasOpened(true)
        if (imageUrls.length > 0) {
          void Image.prefetch(imageUrls)
        }
      }}>
      <Dialog.Handle />
      <ShareCardDialogInner control={control} post={post} enabled={hasOpened} />
    </Dialog.Outer>
  )
}

function ShareCardDialogInner({
  control,
  post,
  enabled,
}: {
  control: DialogControlProps
  post: app.bsky.feed.defs.PostView
  enabled: boolean
}) {
  const {t: l} = useLingui()
  const t = useTheme()
  const haptics = useHaptics()
  const copyToClipboard = useCopyToClipboard()
  const {hasAuth} = useCampusXrpc()
  const requireAuth = useRequireAuth()
  const {availableWidth} = Dialog.useDialogContext()
  const {width: windowWidth, height: windowHeight} = useWindowDimensions()

  const previewRef = useRef<ViewShotRef>(null)
  const copyResetTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const [stageWidth, setStageWidth] = useState(0)
  const [cardHeight, setCardHeight] = useState(0)
  const [mediaReady, setMediaReady] = useState(false)
  const [copied, setCopied] = useState(false)
  const [busy, setBusy] = useState<ShareCardBusyAction>(null)

  useEffect(() => {
    return () => {
      if (copyResetTimer.current) {
        clearTimeout(copyResetTimer.current)
      }
    }
  }, [])

  const cardQuery = useCreateShareCardQuery(post.uri, enabled)
  const card = cardQuery.data ?? null

  const shareUrl = card ? toShareUrl(card.shortPath || card.sharePath) : ''
  const filename = `open-campus-${
    card?.cardId || getPostRkey(post) || 'post'
  }.png`

  const fallbackWidth =
    availableWidth && availableWidth > 0
      ? availableWidth
      : Math.min(Math.max(280, windowWidth - 40), SHARE_CARD_WIDTH)
  const measuredWidth = stageWidth > 0 ? stageWidth : fallbackWidth
  const rawScale = Math.min(1, Math.max(1, measuredWidth) / SHARE_CARD_WIDTH)
  const scale = measuredWidth >= SHARE_CARD_WIDTH - 4 ? 1 : rawScale
  const previewWidth = Math.round(SHARE_CARD_WIDTH * scale)
  const effectiveCardHeight =
    cardHeight > 0 ? cardHeight : PLACEHOLDER_CARD_HEIGHT
  const previewHeight = Math.round(effectiveCardHeight * scale)

  const stageBg = select(t.name, {
    light: t.palette.contrast_50,
    dim: alfUtils.alpha(t.palette.black, 0.35),
    dark: alfUtils.alpha(t.palette.contrast_50, 0.4),
  })

  const webStageMaxHeight = Math.max(260, Math.round(windowHeight * 0.82 - 148))

  const handleStageLayout = (event: LayoutChangeEvent) => {
    const next = Math.floor(event.nativeEvent.layout.width)
    if (next > 0 && next !== stageWidth) {
      setStageWidth(next)
    }
  }

  const captureCard = async () => {
    /*
     * The web capturer is html2canvas. It draws text twice when the captured
     * element lives under a scaled ancestor, which is how the preview is
     * shrunk. Removing that scale while `busy === 'save'` requires a paint.
     */
    if (IS_WEB) await waitForPaint()
    const capture = async () => {
      const uri = await previewRef.current?.capture?.()
      if (!uri) throw new Error('Share card capture returned no data')
      return uri
    }
    return IS_WEB ? withDetachedCspMeta(capture) : capture()
  }

  const onCopyLink = async () => {
    if (!shareUrl || busy) return
    setBusy('copy')
    try {
      const ok = await copyToClipboard(shareUrl, l`Link copied`)
      if (ok) {
        setCopied(true)
        if (copyResetTimer.current) {
          clearTimeout(copyResetTimer.current)
        }
        copyResetTimer.current = setTimeout(() => {
          setCopied(false)
        }, COPY_FEEDBACK_MS)
      }
    } finally {
      setBusy(null)
    }
  }

  const onSave = async () => {
    if (!card || !mediaReady || cardHeight <= 0 || busy) return
    haptics.tap()
    setBusy('save')
    try {
      const uri = await captureCard()
      if (IS_WEB) {
        downloadDataUri(uri, filename)
        haptics.success()
        Toast.show(l`Image downloaded`, {type: 'success'})
      } else {
        // Write-only permission - saving does not require read access.
        const permission = await requestPermissionsAsync(true)
        if (!permission.granted) {
          haptics.error()
          Toast.show(l`Photo library permission is needed to save images`, {
            type: 'error',
          })
          return
        }
        await Asset.create(uri.startsWith('file://') ? uri : `file://${uri}`)
        haptics.success()
        Toast.show(l`Saved to photos`, {type: 'success'})
      }
    } catch (err) {
      logger.error('ShareCardDialog: save failed', {safeMessage: err})
      if (IS_WEB && shareUrl) {
        await copyToClipboard(
          shareUrl,
          l`Image export failed. Post link copied instead.`,
        )
      } else {
        haptics.error()
        Toast.show(l`Save failed. Please try again.`, {type: 'error'})
      }
    } finally {
      setBusy(null)
    }
  }

  const onShare = async () => {
    if (!card || !mediaReady || cardHeight <= 0 || busy) return
    haptics.tap()
    setBusy('share')
    try {
      const isAvailable = await Sharing.isAvailableAsync()
      if (!isAvailable) {
        haptics.error()
        Toast.show(l`System sharing is unavailable on this device`, {
          type: 'error',
        })
        return
      }
      const uri = await captureCard()
      const shareUri = uri.startsWith('file://') ? uri : `file://${uri}`
      control.close(() => {
        void Sharing.shareAsync(shareUri, {
          mimeType: 'image/png',
          UTI: 'image/png',
        }).catch(err => {
          logger.error('ShareCardDialog: share failed', {safeMessage: err})
          Toast.show(l`Share failed. Please try again.`, {type: 'error'})
        })
      })
    } catch (err) {
      logger.error('ShareCardDialog: share failed', {safeMessage: err})
      haptics.error()
      Toast.show(l`Could not generate image. Please try again.`, {
        type: 'error',
      })
    } finally {
      setBusy(null)
    }
  }

  const onLogin = () => {
    haptics.tap()
    control.close(() => {
      requireAuth(() => {})
    })
  }

  const onRetry = () => {
    haptics.tap()
    void cardQuery.refetch()
  }

  const isLinkPending = hasAuth && cardQuery.isPending
  const isMediaPending =
    hasAuth && !cardQuery.isPending && !cardQuery.isError && !mediaReady
  const actionsDisabled =
    !card || !mediaReady || cardHeight <= 0 || busy !== null

  return (
    <Dialog.ScrollableInner
      label={l`Share as image`}
      style={web({maxWidth: SHARE_CARD_WIDTH + 2, overflow: 'hidden'})}
      contentContainerStyle={[
        a.px_0,
        web([a.pt_0, a.pb_0]),
        native([a.pt_lg]),
      ]}>
      <View
        style={[
          a.w_full,
          a.flex_row,
          a.align_center,
          a.px_xl,
          a.py_md,
          a.border_b,
          t.atoms.border_contrast_low,
          t.atoms.bg,
          {minHeight: HEADER_MIN_HEIGHT},
          web({paddingRight: 52}),
        ]}>
        <Text
          numberOfLines={1}
          style={[a.flex_1, a.text_lg, a.font_bold, a.leading_tight]}>
          <Trans>Share as image</Trans>
        </Text>
      </View>

      <View
        onLayout={handleStageLayout}
        style={[
          a.w_full,
          a.align_center,
          {backgroundColor: stageBg},
          scale < 1 && a.py_xs,
          web({
            maxHeight: webStageMaxHeight,
            overflowY: 'auto',
            overscrollBehavior: 'contain',
          }),
        ]}>
        <View
          style={[
            a.relative,
            a.overflow_hidden,
            {
              width: previewWidth,
              height: previewHeight,
            },
          ]}>
          <View
            style={{
              width: SHARE_CARD_WIDTH,
              opacity: cardHeight > 0 ? 1 : 0,
              transform:
                (IS_WEB && busy === 'save') || scale === 1
                  ? undefined
                  : [{scale}],
              transformOrigin: 'top left',
            }}>
            <ShareCard
              post={post}
              viewRef={previewRef}
              shareUrl={shareUrl}
              qrLoading={isLinkPending}
              onLayout={setCardHeight}
              onMediaReady={setMediaReady}
            />
          </View>
          {cardHeight === 0 || (IS_WEB && busy === 'save') ? (
            <View
              style={[
                a.absolute,
                a.inset_0,
                a.align_center,
                a.justify_center,
                {backgroundColor: stageBg},
              ]}>
              <Loader size="lg" />
            </View>
          ) : null}
        </View>
      </View>

      <ShareCardDialogFooter
        hasAuth={hasAuth}
        isLinkPending={isLinkPending}
        isMediaPending={isMediaPending}
        isError={cardQuery.isError}
        error={cardQuery.error}
        shareUrl={shareUrl}
        copied={copied}
        busy={busy}
        actionsDisabled={actionsDisabled}
        onLogin={onLogin}
        onRetry={onRetry}
        onSave={() => void onSave()}
        onShare={() => void onShare()}
        onCopyLink={() => void onCopyLink()}
      />

      <Dialog.Close />
    </Dialog.ScrollableInner>
  )
}

function waitForPaint() {
  return new Promise<void>(resolve => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
  })
}

/**
 * html2canvas clones the document, including its CSP `<meta>`, into a hidden
 * `about:blank` iframe. In Firefox `'self'` in that cloned meta no longer
 * matches the page origin, so same-origin `/blobs` images (such as poll option
 * thumbnails) are blocked from loading. Temporarily detaching the meta from
 * the live head keeps the active document CSP enforced while allowing the
 * clone to load same-origin images; restore it as soon as capture finishes.
 */
async function withDetachedCspMeta<T>(run: () => Promise<T>): Promise<T> {
  if (typeof document === 'undefined') return run()
  const metas = Array.from(document.querySelectorAll('meta')).filter(
    meta =>
      meta.getAttribute('http-equiv')?.toLowerCase() ===
      'content-security-policy',
  )
  const saved = metas.map(meta => ({
    meta,
    parent: meta.parentNode,
    nextSibling: meta.nextSibling,
  }))
  for (const {meta} of saved) meta.remove()
  try {
    return await run()
  } finally {
    for (const {meta, parent, nextSibling} of saved) {
      if (!parent) continue
      parent.insertBefore(
        meta,
        nextSibling?.parentNode === parent ? nextSibling : null,
      )
    }
  }
}

function downloadDataUri(dataUri: string, filename: string) {
  if (typeof document === 'undefined') return
  const link = document.createElement('a')
  link.setAttribute('download', filename)
  link.setAttribute('href', dataUri)
  document.body.appendChild(link)
  link.click()
  document.body.removeChild(link)
}
