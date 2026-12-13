let pendingInviteCode: string | undefined

export function setPendingInviteCode(code?: string): void {
  const normalized = code?.trim()
  pendingInviteCode = normalized ? normalized : undefined
}

export function peekPendingInviteCode(): string | undefined {
  return pendingInviteCode
}

export function clearPendingInviteCode(): void {
  pendingInviteCode = undefined
}
