import {type chat} from '#/lexicons'

export type OtherRequiredData = {
  birthdate?: string
  actorDeclaration?: chat.bsky.actor.declaration.Main
}

export async function prefetchConfig() {}
export async function prefetchAgeAssuranceServerData(_params?: unknown) {}
export async function refetchServerState(_params?: unknown) {}
export function usePatchOtherRequiredData() {
  return (_params?: unknown) => {}
}
export function usePatchServerState() {
  return (_params?: unknown) => {}
}
export function getOtherRequiredDataFromCache(_params: {
  did: string
}): OtherRequiredData | undefined {
  return undefined
}
export function setOtherRequiredDataActorDeclarationCache(_params: {
  did: string
  actorDeclaration: chat.bsky.actor.declaration.Main
}) {}
export function setBirthdateForDid(_params?: unknown) {}
export function setCreatedAtForDid(_params?: unknown) {}
export function clearAgeAssuranceServerDataForAll() {}
export function clearAgeAssuranceServerDataForDid(_params: {did: string}) {}
