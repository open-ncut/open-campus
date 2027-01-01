import {useLingui} from '@lingui/react/macro'

import {OPEN_CAMPUS_CLOSED} from '#/env'
import {type app} from '#/lexicons'

/**
 * Campus links require a session even without an explicit audience label.
 * Only the label affects share destinations and the profile confirmation.
 */
export function useShareDetails(
  type: 'post' | 'profile',
  author: Pick<app.bsky.actor.defs.ProfileViewBasic, 'handle' | 'labels'>,
  isOwnProfile = false,
) {
  const {t: l} = useLingui()
  const hasAudienceRestriction =
    !(type === 'profile' && isOwnProfile) &&
    !!author.labels?.some(label => label.val === '!no-unauthenticated')

  const title =
    type === 'post'
      ? l`Post by @${author.handle} on Open Campus`
      : l`@${author.handle} on Open Campus`

  let loggedInOnlyNotice: string | undefined
  if (OPEN_CAMPUS_CLOSED) {
    loggedInOnlyNotice =
      type === 'post'
        ? l`Recipients must sign in to Open Campus to view this post.`
        : l`Recipients must sign in to Open Campus to view this profile.`
  } else if (hasAudienceRestriction) {
    loggedInOnlyNotice =
      type === 'post'
        ? l`This post is only visible to logged-in users.`
        : l`This profile is only visible to logged-in users.`
  }

  return {title, loggedInOnlyNotice, hasAudienceRestriction}
}
