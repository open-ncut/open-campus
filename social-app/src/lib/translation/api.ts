import {type CampusXrpcClient, campusXrpcFetch} from '#/lib/campus-xrpc'

export const TRANSLATE_TEXT_PATH = '/xrpc/app.openncut.translate.text' as const

export type TranslateTextInput = {
  text: string
  targetLanguage: string
  sourceLanguage?: string
}

export type TranslateTextResponse = {
  translatedText: string
  targetLanguage: string
  sourceLanguage?: string | null
}

/**
 * Translates text via the Open Campus backend XRPC endpoint.
 */
export async function translateText(
  client: CampusXrpcClient,
  input: TranslateTextInput,
  options?: {serviceUrl?: string; signal?: AbortSignal},
): Promise<TranslateTextResponse> {
  return campusXrpcFetch<TranslateTextResponse>({
    path: TRANSLATE_TEXT_PATH,
    method: 'POST',
    body: {
      text: input.text,
      targetLanguage: input.targetLanguage,
      ...(input.sourceLanguage ? {sourceLanguage: input.sourceLanguage} : {}),
    },
    client,
    serviceUrl: options?.serviceUrl,
    requireAuth: true,
    signal: options?.signal,
  })
}
