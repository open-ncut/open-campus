import {type StyleProp, View, type ViewStyle} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {useInviteCodeRequired} from '#/state/queries/service'
import {atoms as a, useTheme} from '#/alf'
import {Button, ButtonText} from '#/components/Button'
import {Text} from '#/components/Typography'
import {OPEN_CAMPUS_CLOSED} from '#/env'

export function LoggedOutAuthButtons({
  onPressSignin,
  onPressCreateAccount,
  hasSession = false,
  closedMode = OPEN_CAMPUS_CLOSED,
  layout = 'row',
  size = 'small',
  showInviteHeading = false,
  includeAccessibilityHints = false,
  openCreateLabelVariant = 'account',
  testID,
  signInTestID,
  createAccountTestID,
  style,
}: {
  onPressSignin: () => void
  onPressCreateAccount: () => void
  hasSession?: boolean
  closedMode?: boolean
  layout?: 'row' | 'column'
  size?: 'small' | 'large'
  showInviteHeading?: boolean
  includeAccessibilityHints?: boolean
  openCreateLabelVariant?: 'account' | 'an-account'
  testID?: string
  signInTestID?: string
  createAccountTestID?: string
  style?: StyleProp<ViewStyle>
}) {
  const {t: l} = useLingui()
  const t = useTheme()
  const inviteCodeRequired = useInviteCodeRequired(closedMode && !hasSession)

  const containerLayout =
    layout === 'column'
      ? [
          a.flex_col,
          showInviteHeading && inviteCodeRequired ? a.gap_xl : a.gap_md,
        ]
      : [a.flex_row, a.flex_wrap, a.gap_sm]

  if (closedMode) {
    const createButton = (
      <Button
        testID={createAccountTestID}
        onPress={onPressCreateAccount}
        label={
          inviteCodeRequired
            ? l`Create account with invite`
            : l`Create account`
        }
        accessibilityHint={
          includeAccessibilityHints
            ? inviteCodeRequired
              ? l`Opens flow to create an Open Campus account with an invite code`
              : l`Opens flow to create an Open Campus account`
            : undefined
        }
        size={size}
        color="secondary">
        <ButtonText>
          {inviteCodeRequired ? (
            <Trans>Create account with invite</Trans>
          ) : (
            <Trans>Create account</Trans>
          )}
        </ButtonText>
      </Button>
    )

    return (
      <View testID={testID} style={[containerLayout, style]}>
        <Button
          testID={signInTestID}
          onPress={onPressSignin}
          label={l`Sign in`}
          accessibilityHint={
            includeAccessibilityHints
              ? l`Opens flow to sign in to your existing Open Campus account`
              : undefined
          }
          size={size}
          color="primary">
          <ButtonText>
            <Trans>Sign in</Trans>
          </ButtonText>
        </Button>

        {showInviteHeading ? (
          <View style={[a.gap_sm]}>
            {inviteCodeRequired && (
              <Text
                style={[
                  a.text_sm,
                  a.font_semi_bold,
                  t.atoms.text_contrast_high,
                ]}>
                <Trans>Have an invite code?</Trans>
              </Text>
            )}
            {createButton}
          </View>
        ) : (
          createButton
        )}
      </View>
    )
  }

  const openCreateLabel =
    openCreateLabelVariant === 'an-account'
      ? l`Create an account`
      : l`Create account`

  return (
    <View testID={testID} style={[containerLayout, style]}>
      <Button
        testID={createAccountTestID}
        onPress={onPressCreateAccount}
        label={openCreateLabel}
        size={size}
        color="primary">
        <ButtonText>
          {openCreateLabelVariant === 'an-account' ? (
            <Trans>Create an account</Trans>
          ) : (
            <Trans>Create account</Trans>
          )}
        </ButtonText>
      </Button>

      <Button
        testID={signInTestID}
        onPress={onPressSignin}
        label={l`Sign in`}
        size={size}
        color="secondary">
        <ButtonText>
          <Trans>Sign in</Trans>
        </ButtonText>
      </Button>
    </View>
  )
}
