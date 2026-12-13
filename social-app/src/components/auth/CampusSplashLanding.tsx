import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {useInviteCodeRequired} from '#/state/queries/service'
import {atoms as a, useTheme} from '#/alf'
import {CampusAuthShell} from '#/components/auth/CampusAuthShell'
import {Button, ButtonText} from '#/components/Button'
import {H1, P, Text} from '#/components/Typography'

export function CampusSplashLanding({
  onDismiss,
  onPressSignin,
  onPressCreateAccount,
}: {
  onDismiss?: () => void
  onPressSignin: () => void
  onPressCreateAccount: () => void
}) {
  const {t: l} = useLingui()
  const t = useTheme()
  const haptics = useHaptics()
  const inviteCodeRequired = useInviteCodeRequired()

  return (
    <CampusAuthShell testID="noSessionView" onDismiss={onDismiss}>
      <View style={[a.gap_sm]}>
        <H1 style={[a.text_4xl, a.font_bold, a.leading_tight, t.atoms.text]}>
          <Trans>Happening on your campus</Trans>
        </H1>
        <P style={[a.text_md, a.leading_relaxed, t.atoms.text_contrast_medium]}>
          <Trans>Sign in to Open Campus to join the conversation.</Trans>
        </P>
      </View>

      <View
        testID="signinOrCreateAccount"
        style={[
          a.w_full,
          inviteCodeRequired ? a.gap_xl : a.gap_md,
          {maxWidth: 360},
        ]}>
        <Button
          testID="signInButton"
          onPress={() => {
            haptics.tap()
            onPressSignin()
          }}
          label={l`Sign in`}
          accessibilityHint={l`Opens flow to sign in to your existing Open Campus account`}
          size="large"
          color="primary">
          <ButtonText>
            <Trans>Sign in</Trans>
          </ButtonText>
        </Button>

        <View style={[a.gap_sm]}>
          {inviteCodeRequired && (
            <Text
              style={[a.text_sm, a.font_semi_bold, t.atoms.text_contrast_high]}>
              <Trans>Have an invite code?</Trans>
            </Text>
          )}
          <Button
            testID="createAccountButton"
            onPress={() => {
              haptics.tap()
              onPressCreateAccount()
            }}
            label={
              inviteCodeRequired
                ? l`Create account with invite`
                : l`Create account`
            }
            accessibilityHint={
              inviteCodeRequired
                ? l`Opens flow to create an Open Campus account with an invite code`
                : l`Opens flow to create an Open Campus account`
            }
            size="large"
            color="secondary">
            <ButtonText>
              {inviteCodeRequired ? (
                <Trans>Create account with invite</Trans>
              ) : (
                <Trans>Create account</Trans>
              )}
            </ButtonText>
          </Button>
        </View>
      </View>
    </CampusAuthShell>
  )
}
