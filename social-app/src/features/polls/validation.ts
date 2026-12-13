import {type PollDraft} from '#/view/com/composer/state/composer'

export const POLL_MIN_OPTIONS = 2
export const POLL_MAX_OPTIONS = 4
export const POLL_MAX_OPTION_CHARS = 25
export const POLL_MIN_DURATION_SECONDS = 60 * 60
export const POLL_MAX_DURATION_SECONDS = 7 * 24 * 60 * 60

export function isPollValid(poll: PollDraft): boolean {
  const options = poll.options.map(option => option.text.trim())
  if (options.length < POLL_MIN_OPTIONS || options.length > POLL_MAX_OPTIONS) {
    return false
  }
  if (
    poll.durationSeconds < POLL_MIN_DURATION_SECONDS ||
    poll.durationSeconds > POLL_MAX_DURATION_SECONDS
  ) {
    return false
  }
  if (
    options.some(
      option =>
        option.length === 0 ||
        option.includes('\n') ||
        option.includes('\r') ||
        Array.from(option).length > POLL_MAX_OPTION_CHARS,
    )
  ) {
    return false
  }
  return (
    new Set(options.map(option => option.toLowerCase())).size === options.length
  )
}
