import {type CampusXrpcClient, campusXrpcFetch} from '#/lib/campus-xrpc'
import {logger} from '#/logger'

export type CreateShareCardResponse = {
  cardId: string
  postUri: string
  sharePath: string
  /** Compact `/s/{cardId}` link used by the QR code and copy action. */
  shortPath?: string
}

export type ResolveShareCardResponse = {
  cardId: string
  sharePath: string
  shortPath?: string
}

export async function createShareCard(
  client: CampusXrpcClient,
  postUri: string,
  options?: {serviceUrl?: string; signal?: AbortSignal},
): Promise<CreateShareCardResponse> {
  return campusXrpcFetch<CreateShareCardResponse>({
    path: '/xrpc/app.openncut.share.createCard',
    method: 'POST',
    body: {postUri},
    client,
    serviceUrl: options?.serviceUrl,
    requireAuth: true,
    signal: options?.signal,
  })
}

/**
 * Expands `/s/{cardId}` back to the canonical post share path.
 */
export function resolveShareCard(
  cardId: string,
  options?: {
    client?: CampusXrpcClient
    serviceUrl?: string
    signal?: AbortSignal
  },
): Promise<ResolveShareCardResponse> {
  return campusXrpcFetch<ResolveShareCardResponse>({
    path: '/xrpc/app.openncut.share.resolveCard',
    params: {cardId},
    client: options?.client,
    serviceUrl: options?.serviceUrl,
    requireAuth: false,
    signal: options?.signal,
  })
}

/**
 * Tracking is best-effort: the landing page must never block or toast because
 * an analytics call failed.
 */
async function track(
  path: `/${string}`,
  body: Record<string, unknown>,
  options?: {client?: CampusXrpcClient; serviceUrl?: string},
) {
  try {
    await campusXrpcFetch<{ok?: boolean}>({
      path,
      method: 'POST',
      body,
      client: options?.client,
      serviceUrl: options?.serviceUrl,
      requireAuth: false,
    })
  } catch (err) {
    logger.info('share-card tracking failed', {safeMessage: err, path})
  }
}

export function trackScan(
  cardId: string,
  options?: {client?: CampusXrpcClient; serviceUrl?: string},
): Promise<void> {
  return track('/xrpc/app.openncut.share.trackScan', {cardId}, options)
}

export function trackPostView(
  postUri: string,
  options?: {client?: CampusXrpcClient; serviceUrl?: string},
): Promise<void> {
  return track('/xrpc/app.openncut.share.trackView', {postUri}, options)
}
