import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'
import {type NativeStackScreenProps} from '@react-navigation/native-stack'

import {useHaptics} from '#/lib/haptics'
import {type CommonNavigatorParams} from '#/lib/routes/types'
import {useLoggedOutViewControls} from '#/state/shell/logged-out'
import {atoms as a, useTheme} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {CampusAuthShell} from '#/components/auth/CampusAuthShell'
import {Button, ButtonText} from '#/components/Button'
import * as Layout from '#/components/Layout'
import {Loader} from '#/components/Loader'
import {H1, P, Text} from '#/components/Typography'
import {formatInviteError, formatInviteInvalidReason} from './errors'
import {clearPendingInviteCode, setPendingInviteCode} from './pending-invite'
import {useValidateInviteQuery} from './queries'

type Props = NativeStackScreenProps<CommonNavigatorParams, 'InviteLanding'>

function decodeInviteCode(raw: string | undefined): string {
  if (!raw) {
    return ''
  }
  try {
    return decodeURIComponent(raw).trim()
  } catch {
    return raw.trim()
  }
}

export function InviteLandingScreen({route}: Props) {
  const t = useTheme()
  const {t: l, i18n} = useLingui()
  const haptics = useHaptics()
  const {requestSwitchToAccount} = useLoggedOutViewControls()
  const code = decodeInviteCode(route.params?.code)
  const hasCode = Boolean(code)

  const validationQuery = useValidateInviteQuery(code)

  const onPressCreateAccount = () => {
    haptics.tap()
    setPendingInviteCode(code)
    requestSwitchToAccount({requestedAccount: 'new'})
  }

  const onPressSignIn = () => {
    haptics.tap()
    clearPendingInviteCode()
    requestSwitchToAccount({requestedAccount: 'none'})
  }

  const reason = hasCode ? validationQuery.data?.reason : 'invalid'
  const invalidReasonText = formatInviteInvalidReason(i18n, reason)
  const errorText = formatInviteError(
    i18n,
    validationQuery.error,
    l`Unable to validate this invite code right now. Check your connection and try again.`,
  )

  return (
    <Layout.Screen testID="InviteLandingScreen" fullBleed>
      <CampusAuthShell>
        {hasCode && validationQuery.isPending ? (
          <View
            testID="inviteLandingLoading"
            style={[a.align_center, a.py_2xl, a.gap_md]}>
            <Loader size="xl" />
            <Text style={[a.text_md, t.atoms.text_contrast_medium]}>
              <Trans>Validating invite code…</Trans>
            </Text>
          </View>
        ) : hasCode && validationQuery.isError ? (
          <View testID="inviteLandingError" style={[a.gap_lg]}>
            <H1 style={[a.text_2xl, a.font_bold, t.atoms.text]}>
              <Trans>Could not validate invite code</Trans>
            </H1>
            <Admonition type="error">{errorText}</Admonition>
            <View style={[a.gap_sm]}>
              <Button
                testID="inviteRetryButton"
                label={l`Retry`}
                size="large"
                color="primary"
                onPress={() => void validationQuery.refetch()}>
                <ButtonText>
                  <Trans>Retry</Trans>
                </ButtonText>
              </Button>
              <Button
                testID="inviteBackToSignInButton"
                label={l`Back to sign in`}
                size="large"
                color="secondary"
                onPress={onPressSignIn}>
                <ButtonText>
                  <Trans>Back to sign in</Trans>
                </ButtonText>
              </Button>
            </View>
          </View>
        ) : hasCode && validationQuery.data?.valid ? (
          <View testID="inviteLandingValid" style={[a.gap_lg]}>
            <View style={[a.gap_sm]}>
              <H1 style={[a.text_3xl, a.font_bold, t.atoms.text]}>
                <Trans>Join Open Campus</Trans>
              </H1>
              <P
                style={[
                  a.text_md,
                  a.leading_snug,
                  t.atoms.text_contrast_medium,
                ]}>
                <Trans>
                  This invite code is valid. Create your account below to get
                  started.
                </Trans>
              </P>
            </View>

            <View
              style={[
                a.rounded_md,
                a.border,
                a.px_lg,
                a.py_md,
                a.gap_2xs,
                t.atoms.bg_contrast_25,
                t.atoms.border_contrast_low,
              ]}>
              <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
                <Trans>Invite code</Trans>
              </Text>
              <Text
                selectable
                testID="inviteLandingCode"
                style={[
                  a.text_xl,
                  a.font_bold,
                  t.atoms.text,
                  {letterSpacing: 1},
                ]}>
                {code}
              </Text>
            </View>

            <View style={[a.gap_sm]}>
              <Button
                testID="inviteCreateAccountButton"
                label={l`Create account`}
                size="large"
                color="primary"
                onPress={onPressCreateAccount}>
                <ButtonText>
                  <Trans>Create account</Trans>
                </ButtonText>
              </Button>

              <Button
                testID="inviteSignInButton"
                label={l`Already have an account? Sign in`}
                size="large"
                color="secondary"
                onPress={onPressSignIn}>
                <ButtonText>
                  <Trans>Already have an account? Sign in</Trans>
                </ButtonText>
              </Button>
            </View>
          </View>
        ) : (
          <View testID="inviteLandingInvalid" style={[a.gap_lg]}>
            <View style={[a.gap_sm]}>
              <H1 style={[a.text_2xl, a.font_bold, t.atoms.text]}>
                <Trans>Invite code unavailable</Trans>
              </H1>
              <P
                testID="inviteLandingReason"
                style={[
                  a.text_md,
                  a.leading_snug,
                  t.atoms.text_contrast_medium,
                ]}>
                {invalidReasonText}
              </P>
            </View>

            <Button
              testID="inviteBackToSignInButton"
              label={l`Back to sign in`}
              size="large"
              color="secondary"
              onPress={onPressSignIn}>
              <ButtonText>
                <Trans>Back to sign in</Trans>
              </ButtonText>
            </Button>
          </View>
        )}
      </CampusAuthShell>
    </Layout.Screen>
  )
}
