import {type QueryClient} from '@tanstack/react-query'

import {type app} from '#/lexicons'
import type * as bsky from '#/types/bsky'

export type ProfileShadowScanner = (
  queryClient: QueryClient,
  did: string,
) => Iterable<bsky.profile.AnyProfileView>

export type PostShadowScanner = (
  queryClient: QueryClient,
  uri: string,
) => Iterable<app.bsky.feed.defs.PostView>

/*
 * Query modules register their cache scanners when they load. This keeps the
 * shadow helpers from statically importing every query module (and its lexicon
 * definitions) into the initial shell bundle; a cache family can only contain
 * data if its query module has already been loaded.
 */
const profileShadowScanners = new Set<ProfileShadowScanner>()
const postShadowScanners = new Set<PostShadowScanner>()

export function registerProfileShadowScanner(
  scanner: ProfileShadowScanner,
): void {
  profileShadowScanners.add(scanner)
}

export function registerPostShadowScanner(scanner: PostShadowScanner): void {
  postShadowScanners.add(scanner)
}

export function getProfileShadowScanners(): ProfileShadowScanner[] {
  return [...profileShadowScanners]
}

export function getPostShadowScanners(): PostShadowScanner[] {
  return [...postShadowScanners]
}
