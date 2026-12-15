import {type QueryClient} from '@tanstack/react-query'

import type * as bsky from '#/types/bsky'

export function* findAllProfilesInQueryData(
  _queryClient: QueryClient,
  _did: string,
): Generator<bsky.profile.AnyProfileView, void> {}
