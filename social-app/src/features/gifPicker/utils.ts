/**
 * GIF search is disabled in open-campus closed mode. These helpers used to
 * rewrite Tenor/Klipy CDN URLs onto Bluesky's gif proxy; they now intentionally
 * return an empty URL so no provider image can be requested even if a caller
 * slips through.
 */
export function gifPreviewUrl(_gifUrl: string) {
  return ''
}

export function klipyUrlToBskyGifUrl(_klipyUrl: string) {
  return ''
}
