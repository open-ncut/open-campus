import {memo, useCallback} from 'react'
import {View} from 'react-native'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {useInviteCodeRequired} from '#/state/queries/service'
import {useLoggedOutViewControls} from '#/state/shell/logged-out'
import {useCloseAllActiveElements} from '#/state/util'
import {Logo} from '#/view/icons/Logo'
import {atoms as a, useTheme} from '#/alf'
import {AppLanguageDropdown} from '#/components/AppLanguageDropdown'
import {Button, ButtonText} from '#/components/Button'
import {Link} from '#/components/Link'
import {Text} from '#/components/Typography'
import {OPEN_CAMPUS_CLOSED} from '#/env'

let NavSignupCard = ({}: {}): React.ReactNode => {
  const {_} = useLingui()
  const t = useTheme()
  const {requestSwitchToAccount} = useLoggedOutViewControls()
  const closeAllActiveElements = useCloseAllActiveElements()
  const inviteCodeRequired = useInviteCodeRequired(OPEN_CAMPUS_CLOSED)

  const showSignIn = useCallback(() => {
    closeAllActiveElements()
    requestSwitchToAccount({requestedAccount: 'none'})
  }, [requestSwitchToAccount, closeAllActiveElements])

  const showCreateAccount = useCallback(() => {
    closeAllActiveElements()
    requestSwitchToAccount({requestedAccount: 'new'})
    // setShowLoggedOut(true)
  }, [requestSwitchToAccount, closeAllActiveElements])

  return (
    <View style={[{maxWidth: 245}]}>
      <Link
        to="/"
        label={
          OPEN_CAMPUS_CLOSED ? _(msg`Open Campus - Home`) : 'Bluesky - Home'
        }>
        <View style={[a.flex_row, a.align_center, a.gap_sm]}>
          <Logo allowVariants={false} width={32} />
          {OPEN_CAMPUS_CLOSED && (
            <Text style={[a.text_lg, a.font_bold, t.atoms.text]}>
              Open Campus
            </Text>
          )}
        </View>
      </Link>

      <View style={[a.pt_lg]}>
        <Text
          style={[a.text_3xl, a.font_bold, {lineHeight: a.text_3xl.fontSize}]}>
          <Trans>Join the conversation</Trans>
        </Text>
      </View>

      <View style={[a.flex_row, a.flex_wrap, a.gap_sm, a.pt_md]}>
        {OPEN_CAMPUS_CLOSED ? (
          <>
            <Button
              onPress={showSignIn}
              label={_(msg`Sign in`)}
              size="small"
              color="primary">
              <ButtonText>
                <Trans>Sign in</Trans>
              </ButtonText>
            </Button>
            <Button
              onPress={showCreateAccount}
              label={
                inviteCodeRequired
                  ? _(msg`Create account with invite`)
                  : _(msg`Create account`)
              }
              size="small"
              color="secondary">
              <ButtonText>
                {inviteCodeRequired ? (
                  <Trans>Create account with invite</Trans>
                ) : (
                  <Trans>Create account</Trans>
                )}
              </ButtonText>
            </Button>
          </>
        ) : (
          <>
            <Button
              onPress={showCreateAccount}
              label={_(msg`Create account`)}
              size="small"
              variant="solid"
              color="primary">
              <ButtonText>
                <Trans>Create account</Trans>
              </ButtonText>
            </Button>
            <Button
              onPress={showSignIn}
              label={_(msg`Sign in`)}
              size="small"
              variant="solid"
              color="secondary">
              <ButtonText>
                <Trans>Sign in</Trans>
              </ButtonText>
            </Button>
          </>
        )}
      </View>

      <View style={[a.mt_md, a.w_full, {height: 32}]}>
        <AppLanguageDropdown />
      </View>
    </View>
  )
}
NavSignupCard = memo(NavSignupCard)
export {NavSignupCard}
