import {View} from 'react-native'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'
import {Trans} from '@lingui/react/macro'

import {HELP_DESK_URL, webLinks} from '#/lib/constants'
import {usePalette} from '#/lib/hooks/usePalette'
import {
  type CommonNavigatorParams,
  type NativeStackScreenProps,
} from '#/lib/routes/types'
import {s} from '#/lib/styles'
import {TextLink} from '#/view/com/util/Link'
import {Text} from '#/view/com/util/text/Text'
import {ScrollView} from '#/view/com/util/Views'
import * as Layout from '#/components/Layout'
import {OPEN_CAMPUS_CLOSED} from '#/env'
import {ViewHeader} from '../com/util/ViewHeader'

type Props = NativeStackScreenProps<CommonNavigatorParams, 'PrivacyPolicy'>
export const PrivacyPolicyScreen = (_props: Props) => {
  const pal = usePalette('default')
  const {_} = useLingui()

  return (
    <Layout.Screen>
      <ViewHeader title={_(msg`Privacy Policy`)} />
      <ScrollView style={[s.hContentRegion, pal.view]}>
        <View style={[s.p20]}>
          {OPEN_CAMPUS_CLOSED ? (
            <>
              <Text style={[pal.text, s.pb10]}>
                <Trans>
                  Open Campus uses your email address for your account and
                  account recovery. Your profile, posts, replies, and media are
                  visible only to signed-in members. If you export or share
                  content outside the site (such as saving a share image), that
                  shared copy is your own action and may be seen by anyone you
                  share it with.
                </Trans>
              </Text>
              <Text style={[pal.text, s.pb10]}>
                <Trans>
                  Open Campus displays copies of public posts from configured
                  campus sources. For questions about your data or to request
                  the removal of a synced post, contact Open Campus Support.
                </Trans>
              </Text>
              <TextLink
                style={pal.link}
                href={HELP_DESK_URL}
                text={_(msg`Contact support`)}
              />
            </>
          ) : (
            <Text style={pal.text}>
              <Trans>
                The Privacy Policy has been moved to{' '}
                <TextLink
                  style={pal.link}
                  href={webLinks.privacy}
                  text="bsky.social/about/support/privacy-policy"
                />
              </Trans>
            </Text>
          )}
        </View>
        <View style={s.footerSpacer} />
      </ScrollView>
    </Layout.Screen>
  )
}
