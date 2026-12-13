import {useState} from 'react'
import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {getOpenCampusWebUrl} from '#/lib/constants'
import {atoms as a, useTheme} from '#/alf'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {Check_Stroke2_Corner0_Rounded as CheckIcon} from '#/components/icons/Check'
import {SquareBehindSquare4_Stroke2_Corner0_Rounded as CopyIcon} from '#/components/icons/SquareBehindSquare4'
import {Text} from '#/components/Typography'
import {useCopyToClipboard} from '#/features/shared/useCopyToClipboard'
import {type CreateInviteResponse} from '../api'

export function IssuedSecretsCard({
  secrets,
  formatDate,
}: {
  secrets: CreateInviteResponse[]
  formatDate: (iso: string) => string
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const copyToClipboard = useCopyToClipboard()
  const [copiedId, setCopiedId] = useState<string | null>(null)

  if (secrets.length === 0) {
    return null
  }

  return (
    <View
      testID="createdInviteCard"
      style={[
        a.w_full,
        a.rounded_md,
        a.border,
        a.p_lg,
        a.gap_md,
        t.atoms.bg_contrast_25,
        {borderColor: t.palette.primary_500},
      ]}>
      <View style={[a.gap_xs]}>
        <Text style={[a.text_md, a.font_semi_bold, t.atoms.text]}>
          <Trans>New invite code</Trans>
        </Text>
        <Text style={[a.text_sm, a.leading_snug, t.atoms.text_contrast_high]}>
          <Trans>
            The full invite code is only shown once. Copy and save it before
            leaving this screen.
          </Trans>
        </Text>
      </View>

      {secrets.map((secret, index) => {
        const isPrimary = index === 0
        const isCopied = copiedId === secret.id

        const handleCopyCode = async () => {
          const ok = await copyToClipboard(secret.code, l`Invite code copied`)
          if (ok) {
            setCopiedId(secret.id)
          }
        }

        return (
          <View
            key={secret.id}
            style={[
              a.gap_sm,
              index > 0 && [a.pt_md, a.border_t, t.atoms.border_contrast_low],
            ]}>
            <View
              style={[
                a.rounded_sm,
                a.border,
                a.px_md,
                a.py_md,
                t.atoms.bg,
                t.atoms.border_contrast_low,
              ]}>
              <Text
                selectable
                testID={
                  isPrimary
                    ? 'createdInviteCodeText'
                    : `createdInviteCodeText:${secret.id}`
                }
                style={[
                  a.text_xl,
                  a.font_bold,
                  a.text_center,
                  t.atoms.text,
                  {letterSpacing: 1},
                ]}>
                {secret.code}
              </Text>
            </View>

            <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
              <Trans>Expires: {formatDate(secret.expiresAt)}</Trans>
            </Text>

            <View style={[a.flex_row, a.flex_wrap, a.gap_sm]}>
              <Button
                testID={
                  isPrimary
                    ? 'copyInviteCodeButton'
                    : `copyInviteCodeButton:${secret.id}`
                }
                label={l`Copy invite code`}
                size="small"
                color="primary"
                style={[a.flex_1]}
                onPress={() => void handleCopyCode()}>
                <ButtonIcon icon={isCopied ? CheckIcon : CopyIcon} />
                <ButtonText>
                  {isCopied ? (
                    <Trans>Copied</Trans>
                  ) : (
                    <Trans context="invite code">Copy code</Trans>
                  )}
                </ButtonText>
              </Button>

              <Button
                testID={
                  isPrimary
                    ? 'copyInviteLinkButton'
                    : `copyInviteLinkButton:${secret.id}`
                }
                label={l`Copy invite link`}
                size="small"
                color="secondary"
                style={[a.flex_1]}
                onPress={() =>
                  void copyToClipboard(
                    getOpenCampusWebUrl(
                      `/invite/${encodeURIComponent(secret.code)}`,
                    ),
                    l`Invite link copied`,
                  )
                }>
                <ButtonIcon icon={CopyIcon} />
                <ButtonText>
                  <Trans>Copy link</Trans>
                </ButtonText>
              </Button>
            </View>
          </View>
        )
      })}
    </View>
  )
}
