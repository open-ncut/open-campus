import {code3ToCode2Strict} from '#/locale/helpers'

export async function guessLanguage(text: string): Promise<string | null> {
  try {
    const {default: lande} = await import('lande')
    const results = lande(text)
    // only return high-confidence results
    if (results[0] && results[0][1] > 0.97) {
      return code3ToCode2Strict(results[0][0]) ?? null
    }
  } catch {}
  return null
}
