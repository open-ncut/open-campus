import {lazy, Suspense} from 'react'

import {
  type HomeTabNavigatorParams,
  type NativeStackScreenProps,
} from '#/lib/routes/types'
import {HomeScreen as LegacyHomeScreen} from '#/view/screens/Home'
import {useAnalytics} from '#/analytics'
import {isFollowingV2HomeForkEnabled} from '#/features/followingV2/eligibility'

const LazyFollowingV2HomeScreen = lazy(() =>
  import('./Home').then(m => ({default: m.HomeScreen})),
)

/**
 * Web-only Home route wrapper. Lazy-loads the Following v2 fork so closed web
 * builds do not bundle it eagerly alongside `LegacyHomeScreen`.
 */
export function HomeScreen(
  props: NativeStackScreenProps<HomeTabNavigatorParams, 'Home' | 'Start'>,
) {
  const ax = useAnalytics()
  return isFollowingV2HomeForkEnabled(ax) ? (
    <Suspense fallback={null}>
      <LazyFollowingV2HomeScreen {...props} />
    </Suspense>
  ) : (
    <LegacyHomeScreen {...props} />
  )
}
