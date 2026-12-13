import {useState} from 'react'
import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {UserAvatar} from '#/view/com/util/UserAvatar'
import * as SettingsList from '#/screens/Settings/components/SettingsList'
import {atoms as a, useTheme} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {Button, ButtonText} from '#/components/Button'
import {Loader} from '#/components/Loader'
import * as Prompt from '#/components/Prompt'
import {Text} from '#/components/Typography'
import {
  type LegacyBinding,
  platformLabel,
  type SyncMode,
  syncModeLabel,
} from '../api'

export function ConnectedAccountsSection({
  bindings,
  isLoading,
  isError,
  errorMessage,
  updatingKey,
  onRetry,
  onUpdate,
  onConfirmDisable,
}: {
  bindings: LegacyBinding[]
  isLoading: boolean
  isError: boolean
  errorMessage?: string
  updatingKey: string | null
  onRetry: () => void
  onUpdate: (
    binding: LegacyBinding,
    patch: {syncMode?: SyncMode; showHeritageBadge?: boolean},
  ) => void
  onConfirmDisable: (binding: LegacyBinding) => void
}) {
  const t = useTheme()
  const {t: l, i18n} = useLingui()
  const haptics = useHaptics()
  const disablePromptControl = Prompt.usePromptControl()
  const [pendingDisable, setPendingDisable] = useState<LegacyBinding | null>(
    null,
  )

  return (
    <SettingsList.Group iconInset={false}>
      <SettingsList.ItemText style={[a.font_semi_bold]}>
        <Trans>Connected accounts</Trans>
      </SettingsList.ItemText>
      <View style={[a.w_full, a.gap_sm]}>
        {isLoading ? (
          <View style={[a.py_md, a.align_center]}>
            <Loader size="sm" />
          </View>
        ) : isError ? (
          <View style={[a.gap_sm]}>
            <Admonition type="error">
              {errorMessage || l`Could not load linked accounts.`}
            </Admonition>
            <Button
              label={l`Retry`}
              size="small"
              color="secondary"
              onPress={onRetry}>
              <ButtonText>
                <Trans>Retry</Trans>
              </ButtonText>
            </Button>
          </View>
        ) : bindings.length === 0 ? (
          <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
            <Trans>No external accounts linked yet.</Trans>
          </Text>
        ) : (
          <View style={[a.w_full]}>
            {bindings.map((binding, idx) => {
              const key = `${binding.platform}:${binding.externalUid}`
              const busy = updatingKey === key
              const title =
                binding.lastExternalNickname ||
                platformLabel(i18n, binding.platform)

              return (
                <View
                  key={key}
                  style={[
                    a.py_md,
                    a.gap_sm,
                    idx > 0 && [a.border_t, t.atoms.border_contrast_low],
                  ]}>
                  <View
                    style={[
                      a.flex_row,
                      a.align_center,
                      a.justify_between,
                      a.gap_sm,
                    ]}>
                    <View
                      style={[a.flex_row, a.align_center, a.gap_sm, a.flex_1]}>
                      <UserAvatar
                        size={36}
                        avatar={binding.avatar}
                        type="user"
                      />
                      <View style={[a.flex_1]}>
                        <Text
                          style={[a.font_semi_bold, a.text_md]}
                          numberOfLines={1}>
                          {title}
                        </Text>
                        <Text
                          style={[a.text_xs, t.atoms.text_contrast_medium]}
                          numberOfLines={1}>
                          {platformLabel(i18n, binding.platform)} ·{' '}
                          {syncModeLabel(i18n, binding.syncMode)}
                        </Text>
                      </View>
                    </View>
                  </View>

                  <View style={[a.flex_row, a.flex_wrap, a.gap_xs]}>
                    <Button
                      label={l`Sync`}
                      size="tiny"
                      color={
                        binding.syncMode === 'mirror_to_owner'
                          ? 'primary'
                          : 'secondary'
                      }
                      disabled={busy}
                      onPress={() => {
                        haptics.tap()
                        onUpdate(binding, {syncMode: 'mirror_to_owner'})
                      }}>
                      <ButtonText>
                        <Trans>Sync</Trans>
                      </ButtonText>
                    </Button>
                    <Button
                      label={l`Pause`}
                      size="tiny"
                      color={
                        binding.syncMode === 'paused' ? 'primary' : 'secondary'
                      }
                      disabled={busy}
                      onPress={() => {
                        haptics.tap()
                        onUpdate(binding, {syncMode: 'paused'})
                      }}>
                      <ButtonText>
                        <Trans>Pause</Trans>
                      </ButtonText>
                    </Button>
                    <Button
                      label={l`Disable`}
                      size="tiny"
                      color={
                        binding.syncMode === 'opt_out'
                          ? 'negative'
                          : 'secondary'
                      }
                      disabled={busy || binding.syncMode === 'opt_out'}
                      onPress={() => {
                        haptics.tap()
                        setPendingDisable(binding)
                        disablePromptControl.open()
                      }}>
                      <ButtonText>
                        <Trans>Disable</Trans>
                      </ButtonText>
                    </Button>
                    <Button
                      label={
                        binding.showHeritageBadge
                          ? l`Hide heritage badge`
                          : l`Show heritage badge`
                      }
                      size="tiny"
                      color={
                        binding.showHeritageBadge
                          ? 'primary_subtle'
                          : 'secondary'
                      }
                      disabled={busy}
                      onPress={() => {
                        haptics.tap()
                        onUpdate(binding, {
                          showHeritageBadge: !binding.showHeritageBadge,
                        })
                      }}>
                      <ButtonText>
                        {binding.showHeritageBadge ? (
                          <Trans>Badge: On</Trans>
                        ) : (
                          <Trans>Badge: Off</Trans>
                        )}
                      </ButtonText>
                    </Button>
                  </View>
                </View>
              )
            })}
          </View>
        )}
      </View>

      <Prompt.Basic
        control={disablePromptControl}
        title={l`Disable syncing for this account?`}
        description={l`This stops future syncing and removes synced posts for this linked account.`}
        confirmButtonCta={l`Disable`}
        confirmButtonColor="negative"
        onConfirm={() => {
          if (pendingDisable) {
            onConfirmDisable(pendingDisable)
          }
        }}
        onClose={() => setPendingDisable(null)}
      />
    </SettingsList.Group>
  )
}
