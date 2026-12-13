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

type Props = NativeStackScreenProps<CommonNavigatorParams, 'TermsOfService'>
export const TermsOfServiceScreen = (_props: Props) => {
  const pal = usePalette('default')
  const {_} = useLingui()

  return (
    <Layout.Screen>
      <ViewHeader title={_(msg`Terms of Service`)} />
      <ScrollView style={[s.hContentRegion, pal.view]}>
        <View style={[s.p20]}>
          {OPEN_CAMPUS_CLOSED ? (
            <>
              <Text style={[pal.text, s.pb10]}>
                <Trans>
                  Share content you have permission to post. Respect others'
                  privacy and keep passwords, student IDs and other private
                  information out of public posts.
                </Trans>
              </Text>
              <Text style={[pal.text, s.pb10]}>
                <Trans>
                  Open Campus includes posts copied from public campus sources.
                  Check official university channels for time-sensitive
                  announcements.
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
              <Trans>The Terms of Service have been moved to</Trans>{' '}
              <TextLink
                style={pal.link}
                href={webLinks.tos}
                text="bsky.social/about/support/tos"
              />
            </Text>
          )}
        </View>
        <View style={s.footerSpacer} />
      </ScrollView>
    </Layout.Screen>
  )
}
