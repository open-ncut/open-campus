import {logger} from '#/logger'
import {OPEN_CAMPUS_CLOSED} from '#/env'

export function useShortenLink() {
  return async (inputUrl: string): Promise<{url: string}> => {
    // Closed mode never calls the go.bsky.app shortener.
    if (OPEN_CAMPUS_CLOSED) return {url: inputUrl}
    const url = new URL(inputUrl)
    const res = await fetch('https://go.bsky.app/link', {
      method: 'POST',
      body: JSON.stringify({
        path: url.pathname,
      }),
      headers: {
        'Content-Type': 'application/json',
      },
    })

    if (!res.ok) {
      logger.error('Failed to shorten link', {safeMessage: res.status})
      return {url: inputUrl}
    }

    return res.json()
  }
}
