import {type PropsWithChildren} from 'react'

type AppConfigResponse = {
  liveNow: {
    allow: string[]
    exceptions: {
      did: string
      allow: string[]
    }[]
  }
}

export const DEFAULT_APP_CONFIG_RESPONSE: AppConfigResponse = {
  liveNow: {
    allow: [],
    exceptions: [],
  },
}

export function Provider({children}: PropsWithChildren<{}>) {
  return <>{children}</>
}

export async function prefetchAppConfig() {}

export function useAppConfig() {
  return DEFAULT_APP_CONFIG_RESPONSE
}
