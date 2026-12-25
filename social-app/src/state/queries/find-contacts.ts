import {type QueryClient} from '@tanstack/react-query'

import {registerProfileShadowScanner} from '#/state/cache/shadow-scanners'
import type * as bsky from '#/types/bsky'

export function* findAllProfilesInQueryData(
  _queryClient: QueryClient,
  _did: string,
): Generator<bsky.profile.AnyProfileView, void> {}

registerProfileShadowScanner(findAllProfilesInQueryData)
