import {useRef, useState} from 'react'
import {useWindowDimensions, View} from 'react-native'
import {type ViewShotRef} from 'react-native-view-shot'
import * as Sharing from 'expo-sharing'
import {Trans, useLingui} from '@lingui/react/macro'

import {useCampusXrpc} from '#/lib/campus-xrpc'
import {useHaptics} from '#/lib/haptics'
import {Asset, requestPermissionsAsync} from '#/lib/media/media-library'
import {cleanError} from '#/lib/strings/errors'
import {toShareUrl} from '#/lib/strings/url-helpers'
import {logger} from '#/logger'
import {useRequireAuth} from '#/state/session'
import {atoms as a, useTheme} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import * as Dialog from '#/components/Dialog'
import {type DialogControlProps} from '#/components/Dialog'
import {ArrowShareRight_Stroke2_Corner2_Rounded as ShareIcon} from '#/components/icons/ArrowShareRight'
import {ChainLink_Stroke2_Corner0_Rounded as ChainLinkIcon} from '#/components/icons/ChainLink'
import {Download_Stroke2_Corner0_Rounded as DownloadIcon} from '#/components/icons/Download'
import {FloppyDisk_Stroke2_Corner0_Rounded as SaveIcon} from '#/components/icons/FloppyDisk'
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
      nativeOptions={{preventExpansion: true}}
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
  const {width: windowWidth} = useWindowDimensions()

  const previewRef = useRef<ViewShotRef>(null)
  const [cardHeight, setCardHeight] = useState(0)
  const [mediaReady, setMediaReady] = useState(false)
  const [busy, setBusy] = useState<'save' | 'share' | 'copy' | null>(null)

  const cardQuery = useCreateShareCardQuery(post.uri, enabled)
  const card = cardQuery.data ?? null

  const shareUrl = card ? toShareUrl(card.shortPath || card.sharePath) : ''
  const filename = `open-campus-${
    card?.cardId || getPostRkey(post) || 'post'
  }.png`

  const available =
    availableWidth && availableWidth > 0
      ? availableWidth
      : Math.min(windowWidth, 600)
  const scale = Math.min(1, Math.max(1, available) / SHARE_CARD_WIDTH)
  const previewWidth = SHARE_CARD_WIDTH * scale
  const previewHeight = cardHeight * scale

  const captureCard = async () => {
    /*
     * The web capturer is html2canvas. It draws text twice when the captured
     * element lives under a scaled ancestor, which is how the preview is
     * shrunk. Removing that scale while `busy === 'save'` requires a paint.
     */
    if (IS_WEB) await waitForPaint()
    const uri = await previewRef.current?.capture?.()
    if (!uri) throw new Error('Share card capture returned no data')
    return uri
  }

  const onCopyLink = async () => {
    if (!shareUrl || busy) return
    setBusy('copy')
    try {
      await copyToClipboard(shareUrl, l`Link copied`)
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
    control.close(() => {
      requireAuth(() => {})
    })
  }

  const actionsDisabled =
    !card || !mediaReady || cardHeight <= 0 || busy !== null

  return (
    <Dialog.ScrollableInner
      label={l`Share as image`}
      contentContainerStyle={[a.p_0]}
      header={
        <Dialog.Header
          renderLeft={() => (
            <Button
              label={l`Done`}
              onPress={() => control.close()}
              size="small"
              color="primary_subtle"
              style={[a.rounded_full]}>
              <ButtonText style={[a.text_md]}>
                <Trans>Done</Trans>
              </ButtonText>
            </Button>
          )}>
          <Dialog.HeaderText>
            <Trans>Share as image</Trans>
          </Dialog.HeaderText>
        </Dialog.Header>
      }>
      <View
        style={[
          a.w_full,
          a.align_center,
          t.atoms.bg_contrast_25,
          {paddingVertical: 20},
        ]}>
        <View
          style={{
            width: previewWidth,
            height: cardHeight > 0 ? previewHeight : undefined,
            overflow: 'hidden',
          }}>
          <View
            style={{
              width: SHARE_CARD_WIDTH,
              transform: IS_WEB && busy === 'save' ? undefined : [{scale}],
              transformOrigin: 'top left',
            }}>
            <ShareCard
              post={post}
              viewRef={previewRef}
              shareUrl={shareUrl}
              qrLoading={cardQuery.isPending && hasAuth}
              onLayout={setCardHeight}
              onMediaReady={setMediaReady}
            />
          </View>
          {IS_WEB && busy === 'save' ? (
            <View
              style={[
                a.absolute,
                a.inset_0,
                a.align_center,
                a.justify_center,
                t.atoms.bg_contrast_25,
              ]}>
              <Loader size="lg" />
            </View>
          ) : null}
        </View>
      </View>

      <View style={[a.px_xl, a.pb_xl, {gap: 16}]}>
        {!hasAuth ? (
          <View style={[a.gap_sm]}>
            <Admonition type="info">
              <Trans>Sign in to generate a share image.</Trans>
            </Admonition>
            <Button
              testID="shareCardLoginBtn"
              label={l`Sign in`}
              size="small"
              color="primary_subtle"
              onPress={onLogin}>
              <ButtonText>
                <Trans>Sign in</Trans>
              </ButtonText>
            </Button>
          </View>
        ) : cardQuery.isPending ? (
          <View
            style={[a.flex_row, a.align_center, a.justify_center, {gap: 8}]}>
            <Loader size="sm" />
            <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
              <Trans>Generating share link...</Trans>
            </Text>
          </View>
        ) : cardQuery.isError ? (
          <View style={[a.gap_sm]}>
            <Admonition type="error">
              {cleanError(cardQuery.error) || l`Could not generate share link.`}
            </Admonition>
            <Button
              testID="shareCardRetryBtn"
              label={l`Retry`}
              size="small"
              color="secondary"
              onPress={() => void cardQuery.refetch()}>
              <ButtonText>
                <Trans>Retry</Trans>
              </ButtonText>
            </Button>
          </View>
        ) : !mediaReady ? (
          <View
            style={[a.flex_row, a.align_center, a.justify_center, {gap: 8}]}>
            <Loader size="sm" />
            <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
              <Trans>Loading images...</Trans>
            </Text>
          </View>
        ) : null}

        <View style={[a.flex_row, {gap: 12}]}>
          {IS_WEB ? (
            <>
              <Button
                testID="shareCardDownloadBtn"
                label={l`Download image`}
                color="primary"
                size="large"
                style={[a.flex_1]}
                disabled={actionsDisabled}
                onPress={() => void onSave()}>
                <ButtonIcon icon={busy === 'save' ? Loader : DownloadIcon} />
                <ButtonText>
                  <Trans>Download image</Trans>
                </ButtonText>
              </Button>
              <Button
                testID="shareCardCopyLinkBtn"
                label={l`Copy link`}
                color="secondary"
                size="large"
                style={[a.flex_1]}
                disabled={!shareUrl || busy !== null}
                onPress={() => void onCopyLink()}>
                <ButtonIcon icon={busy === 'copy' ? Loader : ChainLinkIcon} />
                <ButtonText>
                  <Trans>Copy link</Trans>
                </ButtonText>
              </Button>
            </>
          ) : (
            <>
              <Button
                testID="shareCardShareBtn"
                label={l`Share image`}
                color="primary"
                size="large"
                style={[a.flex_1]}
                disabled={actionsDisabled}
                onPress={() => void onShare()}>
                <ButtonIcon icon={busy === 'share' ? Loader : ShareIcon} />
                <ButtonText>
                  <Trans>Share image</Trans>
                </ButtonText>
              </Button>
              <Button
                testID="shareCardSaveBtn"
                label={l`Save image`}
                color="secondary"
                size="large"
                style={[a.flex_1]}
                disabled={actionsDisabled}
                onPress={() => void onSave()}>
                <ButtonIcon icon={busy === 'save' ? Loader : SaveIcon} />
                <ButtonText>
                  <Trans>Save image</Trans>
                </ButtonText>
              </Button>
            </>
          )}
        </View>
      </View>

      <Dialog.Close />
    </Dialog.ScrollableInner>
  )
}

function waitForPaint() {
  return new Promise<void>(resolve => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
  })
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
