import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {atoms as a, useTheme, web} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {Button, ButtonIcon, ButtonText} from '#/components/Button'
import {PasswordField} from '#/components/forms/PasswordField'
import * as TextField from '#/components/forms/TextField'
import {SquareBehindSquare4_Stroke2_Corner0_Rounded as CopyIcon} from '#/components/icons/SquareBehindSquare4'
import {Loader} from '#/components/Loader'
import * as Prompt from '#/components/Prompt'
import * as Select from '#/components/Select'
import {Text} from '#/components/Typography'
import {useCopyToClipboard} from '#/features/shared/useCopyToClipboard'
import {
  type ChallengeResponse,
  type MigrationAction,
  platformLabel,
  type ShadowCandidate,
} from '../api'
import {type VerifyErrorField} from '../validation'

export type PostOption = {value: string; label: string}

export function ChallengeVerifyStep({
  challenge,
  action,
  selectedShadow,
  postOptions,
  effectivePostId,
  creatingChallenge,
  verifying,
  waitingForSync,
  verifyError,
  errorField,
  newHandle,
  newPassword,
  newDisplayName,
  newEmail,
  inviteCode,
  inviteCodeRequired,
  onRegenerate,
  onSelectPost,
  onChangeHandle,
  onChangePassword,
  onChangeDisplayName,
  onChangeEmail,
  onChangeInviteCode,
  onVerifyAndApply,
}: {
  challenge: ChallengeResponse
  action: MigrationAction
  selectedShadow: ShadowCandidate | null
  postOptions: PostOption[]
  effectivePostId: string
  creatingChallenge: boolean
  verifying: boolean
  waitingForSync: boolean
  verifyError: string | null
  errorField: VerifyErrorField
  newHandle: string
  newPassword: string
  newDisplayName: string
  newEmail: string
  inviteCode: string
  inviteCodeRequired: boolean
  onRegenerate: () => void
  onSelectPost: (postId: string) => void
  onChangeHandle: (value: string) => void
  onChangePassword: (value: string) => void
  onChangeDisplayName: (value: string) => void
  onChangeEmail: (value: string) => void
  onChangeInviteCode: (value: string) => void
  onVerifyAndApply: () => void
}) {
  const t = useTheme()
  const {t: l, i18n} = useLingui()
  const haptics = useHaptics()
  const copyToClipboard = useCopyToClipboard()
  const takedownPromptControl = Prompt.usePromptControl()

  const needsCredentials =
    action === 'claim_upgrade' || action === 'claim_separate'

  const verifyButtonLabel = waitingForSync
    ? l`Waiting for sync confirmation...`
    : action === 'opt_out'
      ? l`Verify and remove`
      : l`Verify and finish`

  const handleSubmitPress = () => {
    haptics.tap()
    if (action === 'opt_out') {
      takedownPromptControl.open()
      return
    }
    onVerifyAndApply()
  }

  return (
    <View style={[a.w_full, a.gap_md]}>
      {/* Focal single-layer container for the one-time verification code */}
      <View style={[a.gap_xs]}>
        <View style={[a.flex_row, a.align_center, a.justify_between, a.gap_sm]}>
          <Text
            style={[a.text_sm, a.font_medium, t.atoms.text_contrast_medium]}>
            <Trans>Verification code (valid for 15 minutes)</Trans>
          </Text>
          <Button
            label={l`Regenerate code`}
            size="tiny"
            color="secondary"
            disabled={creatingChallenge}
            onPress={() => {
              haptics.tap()
              onRegenerate()
            }}>
            <ButtonText>
              <Trans>Regenerate</Trans>
            </ButtonText>
          </Button>
        </View>
        <Button
          label={l`Copy verification code`}
          size="large"
          shape="rectangular"
          color="secondary"
          style={[
            a.px_md,
            a.border,
            t.atoms.border_contrast_low,
            t.atoms.bg_contrast_25,
          ]}
          onPress={() =>
            void copyToClipboard(
              challenge.challengeCode,
              l`Verification code copied`,
            )
          }>
          <Text style={[a.text_lg, a.font_bold, a.flex_1]} selectable>
            {challenge.challengeCode}
          </Text>
          <ButtonIcon icon={CopyIcon} />
        </Button>
      </View>

      {/* Post selector */}
      <View style={[a.gap_xs]}>
        <TextField.LabelText>
          <Trans>Verification post</Trans>
        </TextField.LabelText>
        {postOptions.length > 0 ? (
          <Select.Root value={effectivePostId} onValueChange={onSelectPost}>
            <Select.Trigger label={l`Select verification post`}>
              {({props}) => (
                <Button
                  {...props}
                  label={props.accessibilityLabel}
                  color="secondary"
                  size="large"
                  shape="rectangular"
                  style={[
                    a.w_full,
                    a.justify_between,
                    a.px_md,
                    a.border,
                    t.atoms.border_contrast_low,
                  ]}>
                  <View style={[a.flex_1, a.pr_sm]}>
                    <Select.ValueText
                      placeholder={l`Select a post`}
                      style={[t.atoms.text, a.text_sm, a.text_left]}
                    />
                  </View>
                  <Select.Icon />
                </Button>
              )}
            </Select.Trigger>
            <Select.Content
              label={l`Select verification post`}
              items={postOptions}
              renderItem={({label, value}) => (
                <Select.Item
                  value={value}
                  label={label}
                  style={web([a.pointer])}>
                  <Select.ItemIndicator />
                  <Select.ItemText>{label}</Select.ItemText>
                </Select.Item>
              )}
            />
          </Select.Root>
        ) : (
          <Text style={[a.text_sm, t.atoms.text_contrast_medium]}>
            <Trans>
              No posts available for verification yet. Try again later.
            </Trans>
          </Text>
        )}
        <Text style={[a.text_xs, a.leading_snug, t.atoms.text_contrast_medium]}>
          {l`Open the selected post in ${platformLabel(i18n, challenge.platform)}, reply with the code above using your account (do not post anonymously), then tap Verify.`}
        </Text>
      </View>

      {needsCredentials && (
        <View style={[a.gap_sm, a.pt_xs]}>
          <View>
            <TextField.LabelText>
              <Trans>Username</Trans>
            </TextField.LabelText>
            <TextField.Root isInvalid={errorField === 'handle'}>
              <TextField.Input
                label={l`Username`}
                placeholder={l`e.g. alice`}
                value={newHandle}
                onChangeText={onChangeHandle}
                autoCapitalize="none"
                autoCorrect={false}
              />
            </TextField.Root>
          </View>

          <View>
            <TextField.LabelText>
              <Trans>Password</Trans>
            </TextField.LabelText>
            <PasswordField
              label={l`Password`}
              isInvalid={errorField === 'password'}
              value={newPassword}
              onChangeText={onChangePassword}
              placeholder={l`At least 8 characters`}
            />
          </View>

          <View>
            <TextField.LabelText>
              <Trans>Display name (optional)</Trans>
            </TextField.LabelText>
            <TextField.Root>
              <TextField.Input
                label={l`Display name`}
                placeholder={
                  selectedShadow?.displayName || l`Leave blank to keep original`
                }
                value={newDisplayName}
                onChangeText={onChangeDisplayName}
              />
            </TextField.Root>
          </View>

          <View>
            <TextField.LabelText>
              <Trans>Email (optional)</Trans>
            </TextField.LabelText>
            <TextField.Root>
              <TextField.Input
                label={l`Email`}
                placeholder={l`Used for account recovery`}
                value={newEmail}
                onChangeText={onChangeEmail}
                autoCapitalize="none"
                keyboardType="email-address"
              />
            </TextField.Root>
          </View>

          {inviteCodeRequired && (
            <View>
              <TextField.LabelText>
                <Trans>Invite code</Trans>
              </TextField.LabelText>
              <TextField.Root isInvalid={errorField === 'invite'}>
                <TextField.Input
                  testID="migrationInviteCodeInput"
                  label={l`Invite code`}
                  placeholder={l`OC-XXXX-XXXX-XXXX`}
                  value={inviteCode}
                  onChangeText={onChangeInviteCode}
                  autoCapitalize="characters"
                  autoComplete="off"
                  autoCorrect={false}
                />
              </TextField.Root>
            </View>
          )}
        </View>
      )}

      {waitingForSync && !verifyError && (
        <Admonition type="info">
          <Trans>
            Request submitted, waiting for campus-sync confirmation (up to 30
            seconds)...
          </Trans>
        </Admonition>
      )}

      {verifyError && <Admonition type="error">{verifyError}</Admonition>}

      <Button
        label={verifyButtonLabel}
        color={action === 'opt_out' ? 'negative' : 'primary'}
        size="large"
        disabled={verifying || !effectivePostId}
        onPress={handleSubmitPress}>
        {verifying && <ButtonIcon icon={Loader} />}
        <ButtonText>{verifyButtonLabel}</ButtonText>
      </Button>

      <Prompt.Basic
        control={takedownPromptControl}
        title={l`Remove synced content?`}
        description={l`This verifies your ownership, deletes synced posts for this account, and stops future syncing.`}
        confirmButtonCta={l`Verify and remove`}
        confirmButtonColor="negative"
        onConfirm={onVerifyAndApply}
      />
    </View>
  )
}
