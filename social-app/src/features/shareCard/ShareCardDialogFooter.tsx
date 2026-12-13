import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {cleanError} from '#/lib/strings/errors'
import {atoms as a, native, useBreakpoints, useTheme, web} from '#/alf'
import * as Admonition from '#/components/Admonition'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {ArrowShareRight_Stroke2_Corner2_Rounded as ShareIcon} from '#/components/icons/ArrowShareRight'
import {ChainLink_Stroke2_Corner0_Rounded as ChainLinkIcon} from '#/components/icons/ChainLink'
import {CheckThick_Stroke2_Corner0_Rounded as CheckIcon} from '#/components/icons/Check'
import {Download_Stroke2_Corner0_Rounded as DownloadIcon} from '#/components/icons/Download'
import {FloppyDisk_Stroke2_Corner0_Rounded as SaveIcon} from '#/components/icons/FloppyDisk'
import {Loader} from '#/components/Loader'
import {IS_WEB} from '#/env'

export type ShareCardBusyAction = 'save' | 'share' | 'copy' | null

export function ShareCardDialogFooter({
  hasAuth,
  isLinkPending,
  isMediaPending,
  isError,
  error,
  shareUrl,
  copied,
  busy,
  actionsDisabled,
  onLogin,
  onRetry,
  onSave,
  onShare,
  onCopyLink,
}: {
  hasAuth: boolean
  isLinkPending: boolean
  isMediaPending: boolean
  isError: boolean
  error: unknown
  shareUrl: string
  copied: boolean
  busy: ShareCardBusyAction
  actionsDisabled: boolean
  onLogin: () => void
  onRetry: () => void
  onSave: () => void
  onShare: () => void
  onCopyLink: () => void
}) {
  const {t: l} = useLingui()
  const t = useTheme()
  const {gtPhone} = useBreakpoints()
  const isPreparing = isLinkPending || isMediaPending

  return (
    <View
      style={[
        a.w_full,
        a.border_t,
        t.atoms.border_contrast_low,
        t.atoms.bg,
        a.px_xl,
        a.pt_lg,
        web(a.pb_lg),
        native(a.pb_xs),
        a.gap_md,
      ]}>
      {!hasAuth ? (
        <Admonition.Outer type="info">
          <Admonition.Row style={[a.align_center]}>
            <Admonition.Icon />
            <Admonition.Content>
              <Admonition.Text>
                <Trans>Sign in to generate a share image.</Trans>
              </Admonition.Text>
            </Admonition.Content>
            <Admonition.Button
              testID="shareCardLoginBtn"
              label={l`Sign in`}
              color="primary"
              onPress={onLogin}>
              <ButtonText>
                <Trans>Sign in</Trans>
              </ButtonText>
            </Admonition.Button>
          </Admonition.Row>
        </Admonition.Outer>
      ) : isError ? (
        <Admonition.Outer type="error">
          <Admonition.Row style={[a.align_center]}>
            <Admonition.Icon />
            <Admonition.Content>
              <Admonition.Text>
                {cleanError(error) || l`Could not generate share link.`}
              </Admonition.Text>
            </Admonition.Content>
            <Admonition.Button
              testID="shareCardRetryBtn"
              label={l`Retry`}
              color="secondary"
              onPress={onRetry}>
              <ButtonText>
                <Trans>Retry</Trans>
              </ButtonText>
            </Admonition.Button>
          </Admonition.Row>
        </Admonition.Outer>
      ) : null}

      <View style={[gtPhone ? [a.flex_row, a.gap_md] : [a.gap_sm]]}>
        {IS_WEB ? (
          <>
            <Button
              testID="shareCardDownloadBtn"
              label={l`Download image`}
              color="primary"
              size="large"
              style={[gtPhone && a.flex_1]}
              disabled={actionsDisabled}
              onPress={onSave}>
              <ButtonIcon
                icon={busy === 'save' || isPreparing ? Loader : DownloadIcon}
              />
              <ButtonText>
                {isLinkPending ? (
                  <Trans>Generating share link...</Trans>
                ) : isMediaPending ? (
                  <Trans>Loading images...</Trans>
                ) : (
                  <Trans>Download image</Trans>
                )}
              </ButtonText>
            </Button>
            <Button
              testID="shareCardCopyLinkBtn"
              label={l`Copy link`}
              color="secondary"
              size="large"
              style={[gtPhone && a.flex_1]}
              disabled={!shareUrl || busy !== null}
              onPress={onCopyLink}>
              <ButtonIcon
                icon={
                  busy === 'copy'
                    ? Loader
                    : copied
                      ? CheckIcon
                      : ChainLinkIcon
                }
              />
              <ButtonText>
                {copied ? <Trans>Link copied</Trans> : <Trans>Copy link</Trans>}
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
              style={[gtPhone && a.flex_1]}
              disabled={actionsDisabled}
              onPress={onShare}>
              <ButtonIcon
                icon={busy === 'share' || isPreparing ? Loader : ShareIcon}
              />
              <ButtonText>
                {isLinkPending ? (
                  <Trans>Generating share link...</Trans>
                ) : isMediaPending ? (
                  <Trans>Loading images...</Trans>
                ) : (
                  <Trans>Share image</Trans>
                )}
              </ButtonText>
            </Button>
            <Button
              testID="shareCardSaveBtn"
              label={l`Save image`}
              color="secondary"
              size="large"
              style={[gtPhone && a.flex_1]}
              disabled={actionsDisabled}
              onPress={onSave}>
              <ButtonIcon icon={busy === 'save' ? Loader : SaveIcon} />
              <ButtonText>
                <Trans>Save image</Trans>
              </ButtonText>
            </Button>
          </>
        )}
      </View>
    </View>
  )
}
