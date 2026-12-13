import {View} from 'react-native'
import {Trans} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {atoms as a, useTheme} from '#/alf'
import {CampusAuthShell} from '#/components/auth/CampusAuthShell'
import {LoggedOutAuthButtons} from '#/components/auth/LoggedOutAuthButtons'
import {H1, P} from '#/components/Typography'

export function CampusSplashLanding({
  onDismiss,
  onPressSignin,
  onPressCreateAccount,
}: {
  onDismiss?: () => void
  onPressSignin: () => void
  onPressCreateAccount: () => void
}) {
  const t = useTheme()
  const haptics = useHaptics()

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

      <LoggedOutAuthButtons
        testID="signinOrCreateAccount"
        signInTestID="signInButton"
        createAccountTestID="createAccountButton"
        closedMode
        layout="column"
        size="large"
        showInviteHeading
        includeAccessibilityHints
        style={[a.w_full, {maxWidth: 360}]}
        onPressSignin={() => {
          haptics.tap()
          onPressSignin()
        }}
        onPressCreateAccount={() => {
          haptics.tap()
          onPressCreateAccount()
        }}
      />
    </CampusAuthShell>
  )
}
