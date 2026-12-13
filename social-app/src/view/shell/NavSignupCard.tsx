import {memo} from 'react'
import {View} from 'react-native'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {atoms as a} from '#/alf'
import {AppLanguageDropdown} from '#/components/AppLanguageDropdown'
import {CampusBrandLockup} from '#/components/auth/CampusBrandLockup'
import {LoggedOutAuthButtons} from '#/components/auth/LoggedOutAuthButtons'
import {useLoggedOutAuthActions} from '#/components/auth/useLoggedOutAuthActions'
import {Link} from '#/components/Link'
import {Text} from '#/components/Typography'
import {OPEN_CAMPUS_CLOSED} from '#/env'

let NavSignupCard = ({}: {}): React.ReactNode => {
  const {_} = useLingui()
  const {showSignIn, showCreateAccount} = useLoggedOutAuthActions()

  return (
    <View style={[{maxWidth: 245}]}>
      <Link
        to="/"
        label={
          OPEN_CAMPUS_CLOSED ? _(msg`Open Campus - Home`) : 'Bluesky - Home'
        }>
        <CampusBrandLockup logoWidth={32} showOpenModeWordmark={false} />
      </Link>

      <View style={[a.pt_lg]}>
        <Text
          style={[a.text_3xl, a.font_bold, {lineHeight: a.text_3xl.fontSize}]}>
          <Trans>Join the conversation</Trans>
        </Text>
      </View>

      <LoggedOutAuthButtons
        layout="row"
        size="small"
        style={[a.pt_md]}
        onPressSignin={showSignIn}
        onPressCreateAccount={showCreateAccount}
      />

      <View style={[a.mt_md, a.w_full, {height: 32}]}>
        <AppLanguageDropdown />
      </View>
    </View>
  )
}
NavSignupCard = memo(NavSignupCard)
export {NavSignupCard}
