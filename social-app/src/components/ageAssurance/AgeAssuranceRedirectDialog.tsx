export type AgeAssuranceRedirectDialogState = {
  result: 'success' | 'unknown'
  actorDid: string
}

export function parseAgeAssuranceRedirectDialogState(
  _state?: Record<string, unknown>,
): AgeAssuranceRedirectDialogState | undefined {
  return undefined
}

export function AgeAssuranceRedirectDialog() {
  return null
}
