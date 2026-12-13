import {useEffect} from 'react'
import {View} from 'react-native'
import {Trans, useLingui} from '@lingui/react/macro'
import {
  type NavigationProp,
  StackActions,
  useNavigation,
} from '@react-navigation/native'

import {
  type CommonNavigatorParams,
  type NativeStackScreenProps,
} from '#/lib/routes/types'
import {cleanError} from '#/lib/strings/errors'
import {toShareUrl} from '#/lib/strings/url-helpers'
import {atoms as a, useTheme} from '#/alf'
import {Admonition} from '#/components/Admonition'
import {Button, ButtonText} from '#/components/Button'
import * as Layout from '#/components/Layout'
import {Loader} from '#/components/Loader'
import {IS_WEB} from '#/env'
import {router} from '#/routes'
import {useResolveShareCardQuery} from './queries'

type Props = NativeStackScreenProps<CommonNavigatorParams, 'ShortLink'>

/**
 * Expands `/s/{cardId}` to the canonical post URL. Keeping the resolution in
 * the web app means the same short link works in local development, where the
 * Expo dev server does not proxy `/s/` to the Rust API.
 */
export function ShortLinkScreen({route}: Props) {
  const t = useTheme()
  const {t: l} = useLingui()
  const navigation = useNavigation<NavigationProp<CommonNavigatorParams>>()
  const cardId = route.params.cardId
  const resolveQuery = useResolveShareCardQuery(cardId)

  useEffect(() => {
    const result = resolveQuery.data
    if (!result) return

    if (IS_WEB) {
      window.location.replace(toShareUrl(result.sharePath))
      return
    }

    const [screen, params] = router.matchPath(result.sharePath)
    if (screen !== 'PostThread' || !params.name || !params.rkey) {
      navigation.dispatch(StackActions.replace('NotFound'))
      return
    }
    navigation.dispatch(
      StackActions.replace('PostThread', {
        name: params.name,
        rkey: params.rkey,
        share: params.share,
      }),
    )
  }, [navigation, resolveQuery.data])

  if (resolveQuery.isError) {
    return (
      <Layout.Screen testID="ShortLinkScreenError">
        <Layout.Header.Outer>
          <Layout.Header.BackButton />
          <Layout.Header.Content>
            <Layout.Header.TitleText>
              <Trans>Open link</Trans>
            </Layout.Header.TitleText>
          </Layout.Header.Content>
          <Layout.Header.Slot />
        </Layout.Header.Outer>
        <Layout.Content>
          <View style={[a.p_xl, a.gap_md]}>
            <Admonition type="error">
              {cleanError(resolveQuery.error) ||
                l`Could not open this shared link. Please try again.`}
            </Admonition>
            <Button
              label={l`Retry`}
              size="large"
              color="secondary"
              onPress={() => void resolveQuery.refetch()}>
              <ButtonText>
                <Trans>Retry</Trans>
              </ButtonText>
            </Button>
          </View>
        </Layout.Content>
      </Layout.Screen>
    )
  }

  return (
    <Layout.Screen testID="ShortLinkScreenLoading">
      <View style={[a.flex_1, a.align_center, a.justify_center, t.atoms.bg]}>
        <Loader size="lg" />
      </View>
    </Layout.Screen>
  )
}
