import {
  type CommonNavigatorParams,
  type NativeStackScreenProps,
} from '#/lib/routes/types'
import {makeRecordUri} from '#/lib/strings/url-helpers'
import {PostThread} from '#/screens/PostThread'
import * as Layout from '#/components/Layout'
import {useShareAttribution} from '#/features/shareCard/useShareAttribution'

type Props = NativeStackScreenProps<CommonNavigatorParams, 'PostThread'>
export function PostThreadScreen({route}: Props) {
  const {name, rkey, share: rawShare} = route.params
  const share = typeof rawShare === 'string' ? rawShare : undefined
  const uri = makeRecordUri(name, 'app.bsky.feed.post', rkey)
  useShareAttribution({postUri: uri, share})

  return (
    <Layout.Screen testID="postThreadScreen">
      <PostThread uri={uri} />
    </Layout.Screen>
  )
}
