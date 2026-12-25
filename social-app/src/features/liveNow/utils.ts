import {type I18n} from '@lingui/core'
import {plural} from '@lingui/core/macro'

import {splitApexDomain} from '#/lib/strings/url-helpers'
import {type app} from '#/lexicons'
import {main as appBskyActorStatus} from '#/lexicons/app/bsky/actor/status'
import {main as appBskyEmbedExternal} from '#/lexicons/app/bsky/embed/external'
import * as bsky from '#/types/bsky'

/**
 * Validates a raw status record and returns the typed record, or null if the
 * value is not a valid `app.bsky.actor.status` record.
 */
export function getValidLiveStatusRecord(
  statusRecord: unknown,
): app.bsky.actor.status.Main | null {
  if (!bsky.matches(appBskyActorStatus, statusRecord)) return null
  return statusRecord
}

/**
 * Extracts the external link URI from a status record, if present. Returns an
 * empty string when the record is invalid or has no external embed.
 */
export function getLiveLinkFromStatusRecord(statusRecord: unknown): string {
  const record = getValidLiveStatusRecord(statusRecord)
  if (!record) return ''
  if (!bsky.isType(appBskyEmbedExternal, record.embed)) return ''
  return record.embed.external.uri
}

export function displayDuration(i18n: I18n, durationInMinutes: number) {
  const roundedDurationInMinutes = Math.round(durationInMinutes)
  const hours = Math.floor(roundedDurationInMinutes / 60)
  const minutes = roundedDurationInMinutes % 60
  const minutesString = i18n._(
    plural(minutes, {one: '# minute', other: '# minutes'}),
  )
  return hours > 0
    ? i18n._(
        minutes > 0
          ? plural(hours, {
              one: `# hour ${minutesString}`,
              other: `# hours ${minutesString}`,
            })
          : plural(hours, {
              one: '# hour',
              other: '# hours',
            }),
      )
    : minutesString
}

const serviceUrlToNameMap: Record<string, string> = {
  'twitch.tv': 'Twitch',
  'youtube.com': 'YouTube',
  'nba.com': 'NBA',
  'nba.smart.link': 'nba.smart.link',
  'espn.com': 'ESPN',
  'stream.place': 'Streamplace',
  'skylight.social': 'Skylight',
  'bluecast.app': 'Bluecast',
  'substack.com': 'Substack',
  'beehiiv.com': 'Beehiiv',
}

export function getLiveServiceNames(domains: Set<string>) {
  const names = Array.from(
    new Set(
      Array.from(domains.values())
        .map(d => sanitizeLiveNowHost(d))
        .map(d => serviceUrlToNameMap[d] || d),
    ),
  )
  return {
    names,
    formatted: names.join(', '),
  }
}

export function sanitizeLiveNowHost(hostname: string) {
  // special case this one
  if (hostname === 'nba.smart.link') {
    return hostname
  }
  const [, apex] = splitApexDomain(hostname)
  return apex ? apex.replace(/^www\./, '') : hostname.replace(/^www\./, '')
}

/**
 * Extracts the apex domain from a given URL, for use when matching allowed
 * Live Now hosts.
 */
export function getLiveNowHost(url: string) {
  const {hostname} = new URL(url)
  return sanitizeLiveNowHost(hostname)
}

/**
 * Whether a live status has not yet expired.
 *
 * Called per post, per render while scrolling, so this stays on primitives -
 * `parseISO` plus two `Date` objects showed up in the scroll profile.
 * `Date.parse` returns `NaN` for an unparseable value and `NaN > n` is `false`,
 * which is the same "not active" answer the date-fns version gave.
 */
export function isStatusStillActive(timeStr: string | undefined) {
  if (!timeStr) return false
  return Date.parse(timeStr) > Date.now()
}
