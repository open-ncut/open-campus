import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {HELP_DESK_URL} from '#/lib/constants'
import {usePalette} from '#/lib/hooks/usePalette'
import {
  type CommonNavigatorParams,
  type NativeStackScreenProps,
} from '#/lib/routes/types'
import {s} from '#/lib/styles'
import {TextLink} from '#/view/com/util/Link'
import {Text} from '#/view/com/util/text/Text'
import {ViewHeader} from '#/view/com/util/ViewHeader'
import {CenteredView} from '#/view/com/util/Views'
import * as Layout from '#/components/Layout'
import {OPEN_CAMPUS_CLOSED} from '#/env'

const supportEmail = (
  process.env.EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL as string | undefined
)?.trim()

type Props = NativeStackScreenProps<CommonNavigatorParams, 'Support'>
export const SupportScreen = (_props: Props) => {
  const pal = usePalette('default')
  const {_} = useLingui()

  return (
    <Layout.Screen>
      <ViewHeader title={_(msg`Support`)} />
      <CenteredView>
        <Text type="title-xl" style={[pal.text, s.p20, s.pb5]}>
          {OPEN_CAMPUS_CLOSED ? (
            <Trans>Open Campus Support</Trans>
          ) : (
            <Trans>Support</Trans>
          )}
        </Text>
        {OPEN_CAMPUS_CLOSED ? (
          <>
            <Text style={[pal.text, s.p20]}>
              <Trans>
                If you forgot your password, use the password reset option on
                the sign-in screen. For account questions, content reports or
                feedback, contact your Open Campus site administrator.
              </Trans>
            </Text>
            {supportEmail && (
              <TextLink
                href={`mailto:${supportEmail}`}
                text={supportEmail}
                style={[pal.link, s.p20]}
              />
            )}
          </>
        ) : (
          <Text style={[pal.text, s.p20]}>
            <Trans>
              The support form has been moved. If you need help, please{' '}
              <TextLink
                href={HELP_DESK_URL}
                text={_(msg`click here`)}
                style={pal.link}
              />{' '}
              or visit {HELP_DESK_URL} to get in touch with us.
            </Trans>
          </Text>
        )}
      </CenteredView>
    </Layout.Screen>
  )
}
