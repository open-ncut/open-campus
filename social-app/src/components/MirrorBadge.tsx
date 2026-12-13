import {type Insets, View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {useSession} from '#/state/session'
import {atoms as a, useTheme, web} from '#/alf'
import {Button, ButtonText} from '#/components/Button'
import * as Dialog from '#/components/Dialog'
import {SquareArrowTopRight_Stroke2_Corner0_Rounded as ExternalLinkIcon} from '#/components/icons/Square'
import {Text} from '#/components/Typography'
import {
  extractShadowHintFromProfile,
  getMirrorPlatform,
  isExternalMirrorAccount,
} from '#/features/shared/externalMirror'
import {navigate} from '#/Navigation'
import type * as bsky from '#/types/bsky'

export {isExternalMirrorAccount}

export function MirrorBadge({
  profile,
  width,
}: {
  profile: bsky.profile.AnyProfileView
  width: number
}) {
  const t = useTheme()

  if (!isExternalMirrorAccount(profile)) {
    return null
  }

  return (
    <View>
      <ExternalLinkIcon width={width} fill={t.atoms.text_contrast_low.color} />
    </View>
  )
}

export function MirrorBadgeButton({
  profile,
  width,
  hitSlop,
}: {
  profile: bsky.profile.AnyProfileView
  width: number
  hitSlop: Insets
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const haptics = useHaptics()
  const {currentAccount} = useSession()
  const control = Dialog.useDialogControl()
  const platform = getMirrorPlatform(profile)

  if (!platform) {
    return null
  }

  const shadowHint = extractShadowHintFromProfile(profile)
  const isSelf = profile.did === currentAccount?.did
  const description =
    platform === 'dlxy'
      ? l`Content on this account is synced from Dora Campus.`
      : platform === 'xym'
        ? l`Content on this account is synced from Campus Meow.`
        : l`Content on this account is synced from an external platform.`

  return (
    <>
      <Button
        label={l`External synced account`}
        hitSlop={hitSlop}
        onPress={evt => {
          evt.preventDefault()
          haptics.tap()
          control.open()
        }}>
        {({hovered}) => (
          <View
            style={[
              a.justify_center,
              a.align_center,
              a.transition_transform,
              {
                width,
                height: width,
                transform: [{scale: hovered ? 1.1 : 1}],
              },
            ]}>
            <ExternalLinkIcon
              width={width}
              fill={t.atoms.text_contrast_low.color}
            />
          </View>
        )}
      </Button>
      <Dialog.Outer control={control} nativeOptions={{preventExpansion: true}}>
        <Dialog.Handle />
        <Dialog.ScrollableInner
          label={l`External synced account`}
          style={[web({maxWidth: 320})]}>
          <View style={[a.align_center, a.pb_md]}>
            <ExternalLinkIcon
              width={36}
              fill={t.atoms.text_contrast_medium.color}
            />
          </View>
          <View style={[a.align_center]}>
            <Text
              style={[
                a.leading_snug,
                a.text_center,
                a.pb_xl,
                a.text_md,
                t.atoms.text_contrast_high,
                {maxWidth: 280},
              ]}>
              {description}
            </Text>
          </View>
          <View style={[a.w_full, a.gap_sm]}>
            <Button
              label={l`Got it`}
              onPress={() => control.close()}
              color="primary"
              size="large">
              <ButtonText>
                <Trans>Got it</Trans>
              </ButtonText>
            </Button>
            {shadowHint && !isSelf ? (
              <Button
                label={l`Link or remove content`}
                onPress={() => {
                  haptics.tap()
                  control.close(() => {
                    void navigate({
                      name: 'LegacyMigrationSettings',
                      params: {
                        platform: shadowHint.platform,
                        externalUid: shadowHint.externalUid,
                        shadowDid: shadowHint.shadowDid,
                        displayName: shadowHint.displayName,
                      },
                    })
                  })
                }}
                color="secondary"
                size="large">
                <ButtonText>
                  <Trans>Link or remove content</Trans>
                </ButtonText>
              </Button>
            ) : null}
          </View>
          <Dialog.Close />
        </Dialog.ScrollableInner>
      </Dialog.Outer>
    </>
  )
}
