import {OPEN_CAMPUS_CLOSED} from '#/env'

export function bskyTitle(page: string, unreadCountLabel?: string) {
  const unreadPrefix = unreadCountLabel ? `(${unreadCountLabel}) ` : ''
  return `${unreadPrefix}${page} — ${OPEN_CAMPUS_CLOSED ? 'Open Campus' : 'Bluesky'}`
}
