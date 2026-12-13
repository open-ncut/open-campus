import {type CampusXrpcClient, campusXrpcFetch} from '#/lib/campus-xrpc'

export type InviteCodeOrigin = 'user' | 'admin'
export type InviteCodeServerStatus = 'active' | 'used' | 'revoked' | 'expired'

export type InviteCodeSummary = {
  id: string
  prefix: string
  period?: string
  origin?: InviteCodeOrigin
  status?: InviteCodeServerStatus
  canRevoke?: boolean
  createdAt: string
  expiresAt: string
  usedAt?: string
  revokedAt?: string
}

export type InviteStatusResponse = {
  period: string
  limit: number
  remaining: number
  codes: InviteCodeSummary[]
  cursor?: string
}

export type CreateInviteResponse = {
  code: string
  id: string
  prefix: string
  expiresAt: string
  remaining: number
}

export type RevokeInviteResponse = {
  ok: boolean
}

export type ValidateInviteReason = 'invalid' | 'used' | 'revoked' | 'expired'

export type ValidateInviteResponse = {
  valid: boolean
  reason?: ValidateInviteReason
}

export type InviteCodeStatus = 'available' | 'used' | 'revoked' | 'expired'

export function getInviteCodeStatus(
  item: InviteCodeSummary,
  nowMs: number,
): InviteCodeStatus {
  if (item.status === 'active') {
    return 'available'
  }
  if (
    item.status === 'used' ||
    item.status === 'revoked' ||
    item.status === 'expired'
  ) {
    return item.status
  }
  if (item.usedAt) {
    return 'used'
  }
  if (item.revokedAt) {
    return 'revoked'
  }
  const expiresMs = Date.parse(item.expiresAt)
  if (Number.isNaN(expiresMs) || expiresMs <= nowMs) {
    return 'expired'
  }
  return 'available'
}

export function getInviteStatus(
  client: CampusXrpcClient,
  params?: {limit?: number; cursor?: string},
): Promise<InviteStatusResponse> {
  return campusXrpcFetch<InviteStatusResponse>({
    path: '/xrpc/app.openncut.invite.getStatus',
    params: params ? {limit: params.limit, cursor: params.cursor} : undefined,
    client,
  })
}

export function createInvite(
  client: CampusXrpcClient,
): Promise<CreateInviteResponse> {
  return campusXrpcFetch<CreateInviteResponse>({
    path: '/xrpc/app.openncut.invite.create',
    method: 'POST',
    body: {},
    client,
  })
}

export function revokeInvite(
  client: CampusXrpcClient,
  id: string,
): Promise<RevokeInviteResponse> {
  return campusXrpcFetch<RevokeInviteResponse>({
    path: '/xrpc/app.openncut.invite.revoke',
    method: 'POST',
    body: {id},
    client,
  })
}

export function validateInvite(
  code: string,
  options?: {client?: CampusXrpcClient; serviceUrl?: string},
): Promise<ValidateInviteResponse> {
  return campusXrpcFetch<ValidateInviteResponse>({
    path: '/xrpc/app.openncut.invite.validate',
    method: 'POST',
    body: {code},
    client: options?.client,
    serviceUrl: options?.serviceUrl,
    requireAuth: false,
  })
}
