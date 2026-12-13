import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {atoms as a, useTheme} from '#/alf'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {Loader} from '#/components/Loader'
import {Text} from '#/components/Typography'
import {type InviteCodeStatus, type InviteCodeSummary} from '../api'

export function InviteCodeRow({
  item,
  status,
  formatDate,
  isRevoking,
  showDivider,
  onRequestRevoke,
}: {
  item: InviteCodeSummary
  status: InviteCodeStatus
  formatDate: (iso: string) => string
  isRevoking: boolean
  showDivider: boolean
  onRequestRevoke: () => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const isAdminOrigin = item.origin === 'admin'
  const canRevoke =
    item.canRevoke ??
    (!isAdminOrigin &&
      !item.usedAt &&
      !item.revokedAt &&
      status === 'available')

  const statusLabel =
    status === 'available'
      ? l`Available`
      : status === 'used'
        ? l`Used`
        : status === 'revoked'
          ? l`Revoked`
          : l`Expired`

  const badgeColors =
    status === 'available'
      ? {
          bg: t.palette.primary_50,
          text: t.palette.primary_600,
        }
      : status === 'revoked'
        ? {
            bg: t.palette.negative_50,
            text: t.palette.negative_600,
          }
        : {
            bg: t.palette.contrast_50,
            text: t.palette.contrast_600,
          }

  return (
    <View
      style={[
        a.w_full,
        a.py_md,
        a.gap_xs,
        showDivider && [a.border_t, t.atoms.border_contrast_low],
      ]}>
      <View style={[a.flex_row, a.align_center, a.justify_between, a.gap_sm]}>
        <View style={[a.flex_row, a.align_center, a.gap_sm, a.flex_1]}>
          <Text style={[a.text_md, a.font_semi_bold, t.atoms.text]}>
            {item.prefix}-****-****
          </Text>
          <View
            style={[
              a.rounded_xs,
              a.px_xs,
              a.py_2xs,
              {backgroundColor: badgeColors.bg},
            ]}>
            <Text
              style={[a.text_xs, a.font_semi_bold, {color: badgeColors.text}]}>
              {statusLabel}
            </Text>
          </View>
          {isAdminOrigin && (
            <View
              style={[
                a.rounded_xs,
                a.px_xs,
                a.py_2xs,
                {backgroundColor: t.palette.contrast_50},
              ]}>
              <Text
                style={[
                  a.text_xs,
                  a.font_semi_bold,
                  {color: t.palette.contrast_600},
                ]}>
                <Trans>Admin issued</Trans>
              </Text>
            </View>
          )}
        </View>

        {canRevoke && (
          <Button
            testID={`revokeInviteButton:${item.id}`}
            label={l`Revoke`}
            size="tiny"
            color="negative_subtle"
            disabled={isRevoking}
            onPress={onRequestRevoke}>
            {isRevoking ? (
              <ButtonIcon icon={Loader} />
            ) : (
              <ButtonText>
                <Trans>Revoke</Trans>
              </ButtonText>
            )}
          </Button>
        )}
      </View>

      <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
        <Trans>Created: {formatDate(item.createdAt)}</Trans>
      </Text>
      <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
        <Trans>Expires: {formatDate(item.expiresAt)}</Trans>
      </Text>
    </View>
  )
}
