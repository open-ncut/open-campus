import {type Insets} from 'react-native'
import {type Service} from '@atproto/lex'
import {type DidString} from '@atproto/syntax'

import {IS_WEB, OPEN_CAMPUS_CLOSED} from '#/env'
import {
  BLUESKY_PROXY_DID,
  CHAT_PROXY_DID,
  MOD_PROXY_DID,
  OPEN_CAMPUS_DID,
  OPEN_CAMPUS_PLC_DIRECTORY_URL,
  OPEN_CAMPUS_SERVICE,
} from '#/env/common'
import {type app} from '#/lexicons'

export {OPEN_CAMPUS_DID, OPEN_CAMPUS_PLC_DIRECTORY_URL, OPEN_CAMPUS_SERVICE}
/**
 * The local moderation service DID. The server publishes it as
 * `did:web:labeler.<domain>`; keep the client subscribed to it so labels from
 * the campus moderation inbox are actually interpreted by the moderation SDK.
 */
export const OPEN_CAMPUS_LABELER_DID: DidString =
  (process.env.EXPO_PUBLIC_OPEN_CAMPUS_LABELER_DID as DidString | undefined) ||
  (OPEN_CAMPUS_DID.startsWith('did:web:')
    ? `did:web:labeler.${OPEN_CAMPUS_DID.slice('did:web:'.length)}`
    : 'did:web:labeler.campus.local')

export const LOCAL_DEV_SERVICE = OPEN_CAMPUS_SERVICE
export const STAGING_SERVICE = OPEN_CAMPUS_SERVICE
export const BSKY_SERVICE = OPEN_CAMPUS_SERVICE
export const BSKY_SERVICE_DID = OPEN_CAMPUS_DID
export const PUBLIC_BSKY_SERVICE = OPEN_CAMPUS_SERVICE
export const DEFAULT_SERVICE = OPEN_CAMPUS_SERVICE
const HELP_DESK_LANG = 'en-us'
export const HELP_DESK_URL = OPEN_CAMPUS_CLOSED
  ? '/support'
  : `https://blueskyweb.zendesk.com/hc/${HELP_DESK_LANG}`
export const FEEDBACK_FORM_URL = OPEN_CAMPUS_CLOSED
  ? HELP_DESK_URL
  : `${HELP_DESK_URL}/requests/new`

export function getOpenCampusServiceOrigin(): string | undefined {
  try {
    const origin = new URL(OPEN_CAMPUS_SERVICE).origin
    return origin && origin !== 'null' ? origin : undefined
  } catch {
    return undefined
  }
}

export function getOpenCampusWebOrigin(): string {
  if (IS_WEB && typeof window !== 'undefined') {
    const origin = window.location?.origin
    if (origin && origin !== 'null') {
      return origin
    }
  }
  return getOpenCampusServiceOrigin() ?? OPEN_CAMPUS_SERVICE
}

/** Open the public page without leaving an in-progress account form. */
export function getOpenCampusWebUrl(path: string) {
  return new URL(path, getOpenCampusWebOrigin()).href
}
/*
 * Chat (DMs and group chats) is served directly by the local Open Campus
 * server's `chat.bsky.*` XRPC implementation, so messages never leave the
 * local service.
 */
export const CHAT_SERVICE = OPEN_CAMPUS_SERVICE
export const BSKY_DOWNLOAD_URL = OPEN_CAMPUS_CLOSED
  ? getOpenCampusWebUrl('/')
  : 'https://bsky.app/download'
export const STARTER_PACK_DEFAULT_SIZE = 150
export const STARTER_PACK_MAX_SIZE = 500
export const CARD_ASPECT_RATIO = 1200 / 630

// HACK
// Yes, this is exactly what it looks like. It's a hard-coded constant
// reflecting the number of new users in the last week. We don't have
// time to add a route to the servers for this so we're just going to hard
// code and update this number with each release until we can get the
// server route done.
// -prf
export const JOINED_THIS_WEEK = 560000 // estimate as of 12/18/24

export const DISCOVER_DEBUG_DIDS: Record<string, true> = {
  'did:plc:oisofpd7lj26yvgiivf3lxsi': true, // hailey.at
  'did:plc:p2cp5gopk7mgjegy6wadk3ep': true, // samuel.bsky.team
  'did:plc:ragtjsm2j2vknwkz3zp4oxrd': true, // pfrazee.com
  'did:plc:vpkhqolt662uhesyj6nxm7ys': true, // why.bsky.team
  'did:plc:3jpt2mvvsumj2r7eqk4gzzjz': true, // esb.lol
  'did:plc:vjug55kidv6sye7ykr5faxxn': true, // emilyliu.me
  'did:plc:tgqseeot47ymot4zro244fj3': true, // iwsmith.bsky.social
  'did:plc:2dzyut5lxna5ljiaasgeuffz': true, // darrin.bsky.team
}

export const MAX_DISPLAY_NAME = 64
export const MAX_DESCRIPTION = 256
export const MAX_PRONOUNS = 20

export const MAX_GRAPHEME_LENGTH = 2000

export const MAX_DRAFT_GRAPHEME_LENGTH = 2000

export const MAX_DM_GRAPHEME_LENGTH = 1000

export const MAX_GROUP_NAME_GRAPHEME_LENGTH = 50

// Recommended is 100 per: https://www.w3.org/WAI/GL/WCAG20/tests/test3.html
// but increasing limit per user feedback
export const MAX_ALT_TEXT = 2000

export const MAX_REPORT_REASON_GRAPHEME_LENGTH = 2000

/** Moderation inbox badges display 99+ at or above this unread count. */
export const UNREAD_NOTIFICATION_CAP = 100

export function IS_TEST_USER(handle?: string) {
  return handle && handle?.endsWith('.test')
}

export function IS_PROD_SERVICE(url?: string) {
  return url && url !== STAGING_SERVICE && !url.startsWith(LOCAL_DEV_SERVICE)
}

export const PROD_DEFAULT_FEED = (rkey: string) =>
  `at://did:plc:z72i7hdynmk6r22z27h6tvur/app.bsky.feed.generator/${rkey}` as const

export const STAGING_DEFAULT_FEED = (rkey: string) =>
  `at://did:plc:yofh3kx63drvfljkibw5zuxo/app.bsky.feed.generator/${rkey}`

export const PROD_FEEDS = [
  `feedgen|${PROD_DEFAULT_FEED('whats-hot')}`,
  `feedgen|${PROD_DEFAULT_FEED('thevids')}`,
  `feedgen|${PROD_DEFAULT_FEED('atmosphere-activity')}`,
  `feedgen|${PROD_DEFAULT_FEED('atmosphere-articles')}`,
  `feedgen|${PROD_DEFAULT_FEED('atmosphere-galleries')}`,
]

export const STAGING_FEEDS = [
  `feedgen|${STAGING_DEFAULT_FEED('whats-hot')}`,
  `feedgen|${STAGING_DEFAULT_FEED('thevids')}`,
]

export const IMAGE_SIZE_CONFIG_POSTS = {
  maxDimension: 4000,
  maxSize: 2000000,
}

export const IMAGE_SIZE_CONFIG_2K_1MB = {
  maxDimension: 2000,
  maxSize: 1000000,
}

export const IMAGE_SIZE_CONFIG_POLL_OPTIONS = {
  maxDimension: 1600,
  maxSize: 1000000,
}

/*
 * Link metadata and favicon fetching used to go through cardyb. Closed mode
 * removes those proxies entirely: link cards render from text already in the
 * record, and favicons only use local blobs uploaded by the user.
 */
export const STATUS_PAGE_URL = OPEN_CAMPUS_CLOSED
  ? '/support'
  : 'https://status.bsky.app/'

// Hitslop constants
export const createHitslop = (size: number): Insets => ({
  top: size,
  left: size,
  bottom: size,
  right: size,
})
export const HITSLOP_10 = createHitslop(10)
export const HITSLOP_20 = createHitslop(20)
export const HITSLOP_30 = createHitslop(30)
export const LANG_DROPDOWN_HITSLOP = {top: 10, bottom: 10, left: 4, right: 4}
export const BACK_HITSLOP = HITSLOP_30
export const MAX_POST_LINES = 25

export const BSKY_APP_ACCOUNT_DID = 'did:plc:z72i7hdynmk6r22z27h6tvur'
export const BLUESKY_MODERATION_DID =
  'did:plc:ar7c4by46qjdydhdevvrndac' as DidString

export const BSKY_FEED_OWNER_DIDS = [
  BSKY_APP_ACCOUNT_DID,
  OPEN_CAMPUS_DID,
  'did:plc:vpkhqolt662uhesyj6nxm7ys',
  'did:plc:q6gjnaw2blty4crticxkmujt',
]

export const TRENDING_DID = 'did:plc:qrz3lhbyuxbeilrc6nekdqme'
export const TRENDING_HANDLE = 'trending.bsky.app'

export const DISCOVER_FEED_URI = OPEN_CAMPUS_CLOSED
  ? (`at://${OPEN_CAMPUS_DID}/app.bsky.feed.generator/discover` as const)
  : PROD_DEFAULT_FEED('whats-hot')
export const DISCOVER_HEAD_SIZE = 10
export const CAMPUS_ALL_FEED_URI =
  `at://${OPEN_CAMPUS_DID}/app.bsky.feed.generator/all` as const
export const CAMPUS_WALL_FEED_URI =
  `at://${OPEN_CAMPUS_DID}/app.bsky.feed.generator/campus-wall` as const
export const LOCAL_FEED_URI =
  `at://${OPEN_CAMPUS_DID}/app.bsky.feed.generator/local` as const
/**
 * The local feed is the only source of campus videos, so Discover and Explore
 * use it for their video cards. It also contains text and image posts, though,
 * so it must not be treated as a video-only feed.
 */
export const VIDEO_FEED_URI = LOCAL_FEED_URI
export const STAGING_VIDEO_FEED_URI = VIDEO_FEED_URI
/**
 * Feeds rendered with the native video grid. That layout keeps only posts with
 * a video embed, so it is reserved for feeds that contain nothing else. Open
 * Campus has no such feed today.
 */
export const VIDEO_FEED_URIS: string[] = []
export const DISCOVER_SAVED_FEED = {
  type: 'feed',
  value: DISCOVER_FEED_URI,
  pinned: true,
}
export const TIMELINE_SAVED_FEED = {
  type: 'timeline',
  value: 'following',
  pinned: true,
}
export const VIDEO_SAVED_FEED = {
  type: 'feed',
  value: VIDEO_FEED_URI,
  pinned: true,
}

export const RECOMMENDED_SAVED_FEEDS: Pick<
  app.bsky.actor.defs.SavedFeed,
  'type' | 'value' | 'pinned'
>[] = [TIMELINE_SAVED_FEED, DISCOVER_SAVED_FEED]

export const KNOWN_SHUTDOWN_FEEDS = [
  'at://did:plc:wqowuobffl66jv3kpsvo7ak4/app.bsky.feed.generator/the-algorithm', // for you by skygaze
]

/*
 * GIF search is disabled in closed mode (its UI entry points are gated, and
 * `GIF_SERVICE` stays local so no code path can reach a third-party GIF host).
 * Video upload is served locally by Open Campus via `VIDEO_SERVICE` below.
 */
export const GIF_SERVICE = OPEN_CAMPUS_SERVICE

export const GIF_KLIPY_SEARCH = (params: string) =>
  `${GIF_SERVICE}/klipy/v2/search?${params}`
export const GIF_KLIPY_FEATURED = (params: string) =>
  `${GIF_SERVICE}/klipy/v2/featured?${params}`

export const MAX_LABELERS = 20

export const VIDEO_SERVICE = OPEN_CAMPUS_SERVICE
export const VIDEO_SERVICE_DID = OPEN_CAMPUS_DID

export const VIDEO_MAX_DURATION_MS = 10 * 60 * 1000 // 10 minutes in milliseconds
/**
 * Maximum size of a video in megabytes, _not_ mebibytes. Backend uses
 * ISO megabytes.
 */
export const VIDEO_MAX_SIZE_MB = 300
export const VIDEO_MAX_SIZE = VIDEO_MAX_SIZE_MB * 1000 * 1000 // 300mb

export const SUPPORTED_MIME_TYPES = [
  'video/mp4',
  'video/mpeg',
  'video/webm',
  'video/quicktime',
  'image/gif',
] as const

export type SupportedMimeTypes = (typeof SUPPORTED_MIME_TYPES)[number]

export const EMOJI_REACTION_LIMIT = 5

export const urls = {
  website: {
    blog: {
      findFriendsAnnouncement: OPEN_CAMPUS_CLOSED
        ? HELP_DESK_URL
        : 'https://bsky.social/about/blog/12-16-2025-find-friends',
      initialVerificationAnnouncement: OPEN_CAMPUS_CLOSED
        ? HELP_DESK_URL
        : `https://bsky.social/about/blog/04-21-2025-verification`,
      searchTipsAndTricks: OPEN_CAMPUS_CLOSED
        ? HELP_DESK_URL
        : 'https://bsky.social/about/blog/05-31-2024-search',
    },
    support: {
      findFriendsPrivacyPolicy: OPEN_CAMPUS_CLOSED
        ? '/support/privacy'
        : 'https://bsky.social/about/support/find-friends-privacy-policy',
    },
  },
}

export const PUBLIC_APPVIEW = OPEN_CAMPUS_SERVICE
export const PUBLIC_APPVIEW_DID = OPEN_CAMPUS_DID
export const PUBLIC_STAGING_APPVIEW_DID = OPEN_CAMPUS_DID

export const DEV_ENV_APPVIEW =
  process.env.EXPO_PUBLIC_DEV_ENV_APPVIEW_URL || OPEN_CAMPUS_SERVICE

// temp hack for e2e - esb
export const BLUESKY_PROXY_HEADER = {
  value: `${BLUESKY_PROXY_DID}#bsky_appview`,
  get() {
    return this.value as Service
  },
  set(value: string) {
    this.value = value
  },
}

/**
 * The chat service's proxy target, in the `did#service_id` form a lex client's
 * `service` option takes. A client constructed with it emits `atproto-proxy:
 * <this value>` on every request, which is what routes `chat.bsky.*` calls to
 * the chat service.
 *
 * The DID comes from the env-configurable `CHAT_PROXY_DID` (via
 * `EXPO_PUBLIC_CHAT_PROXY_DID`) rather than a hard-coded constant, so the
 * target can be retargeted per environment.
 */
export const CHAT_PROXY_SERVICE: Service = `${CHAT_PROXY_DID}#bsky_chat`

/**
 * Moderation service, in the `did#service_id` form a lex client's per-call
 * `service` option takes. Passing it emits `atproto-proxy: <this value>` on that
 * one request. The DID defaults to Bluesky's labeler but can be overridden for
 * local Ozone development.
 *
 * Reports and appeals aimed at a DIFFERENT labeler build their own value from
 * that labeler's creator did instead, so this is a per-call option rather than a
 * client-level one like {@link CHAT_PROXY_SERVICE}.
 */
export const MOD_PROXY_SERVICE: Service = `${MOD_PROXY_DID || BLUESKY_MODERATION_DID}#atproto_labeler`

/**
 * The notification service's proxy target, in the `did#service_id` form a lex
 * client's per-call `service` option takes. Passing it emits `atproto-proxy:
 * <this value>` on that one request, which is what routes push registration to
 * the notification service (replaces the old
 * `BLUESKY_NOTIF_SERVICE_HEADERS`).
 */
export const NOTIF_SERVICE: Service = `${BLUESKY_PROXY_DID}#bsky_notif`

export const webLinks = {
  tos: OPEN_CAMPUS_CLOSED
    ? '/support/tos'
    : 'https://bsky.social/about/support/tos',
  privacy: OPEN_CAMPUS_CLOSED
    ? '/support/privacy'
    : 'https://bsky.social/about/support/privacy-policy',
  community: `https://bsky.social/about/support/community-guidelines`,
  communityDeprecated: `https://bsky.social/about/support/community-guidelines-deprecated`,
}
