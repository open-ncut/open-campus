import {View} from 'react-native'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {atoms as a, useBreakpoints, useTheme, web} from '#/alf'
import {CampusBrandLockup} from '#/components/auth/CampusBrandLockup'
import {LoggedOutAuthButtons} from '#/components/auth/LoggedOutAuthButtons'
import {useLoggedOutAuthActions} from '#/components/auth/useLoggedOutAuthActions'
import * as Dialog from '#/components/Dialog'
import {useGlobalDialogsControlContext} from '#/components/dialogs/Context'
import {Text} from '#/components/Typography'
import {IS_NATIVE, OPEN_CAMPUS_CLOSED} from '#/env'

export function SigninDialog() {
  const {signinDialogControl: control} = useGlobalDialogsControlContext()
  return (
    <Dialog.Outer control={control}>
      <Dialog.Handle />
      <SigninDialogInner control={control} />
    </Dialog.Outer>
  )
}

function SigninDialogInner({}: {control: Dialog.DialogOuterProps['control']}) {
  const t = useTheme()
  const {_} = useLingui()
  const {gtMobile} = useBreakpoints()
  const {showSignIn, showCreateAccount} = useLoggedOutAuthActions()

  return (
    <Dialog.ScrollableInner
      label={
        OPEN_CAMPUS_CLOSED
          ? _(msg`Sign in to Open Campus`)
          : _(msg`Sign in to Bluesky or create a new account`)
      }
      style={[a.w_full, gtMobile && web({width: 'auto', maxWidth: 420})]}>
      <View style={[!IS_NATIVE && a.p_2xl]}>
        <CampusBrandLockup
          logoWidth={36}
          logotypeWidth={120}
          logotypeTopOffset={6}
          textStyle={[a.text_2xl]}
          style={[a.justify_center, a.pb_lg]}
        />

        <Text
          style={[
            a.text_lg,
            a.text_center,
            t.atoms.text,
            a.pb_2xl,
            a.leading_snug,
            a.mx_auto,
            {
              maxWidth: 300,
            },
          ]}>
          <Trans>
            Sign in or create your account to join the conversation!
          </Trans>
        </Text>

        <LoggedOutAuthButtons
          layout="column"
          size="large"
          openCreateLabelVariant="an-account"
          onPressSignin={showSignIn}
          onPressCreateAccount={showCreateAccount}
        />

        {IS_NATIVE && <View style={{height: 10}} />}
      </View>

      <Dialog.Close />
    </Dialog.ScrollableInner>
  )
}
