import {type ReactNode} from 'react'

import {type Geolocation} from '#/geolocation/types'

export * from '#/geolocation/types'

const EMPTY_GEO: Geolocation = {
  countryCode: undefined,
  regionCode: undefined,
  serviceGeolocation: undefined,
  deviceGeolocation: undefined,
}

export async function resolve() {}

export function useGeolocation(): Geolocation {
  return EMPTY_GEO
}

export function useDeviceGeolocationApi() {
  return {
    setDeviceGeolocation(_geo: Geolocation) {},
  }
}

export function useIsDeviceGeolocationGranted() {
  return false
}

export function useRequestDeviceGeolocation() {
  return () =>
    Promise.resolve({
      granted: false,
      canAskAgain: false,
      location: undefined as Geolocation | undefined,
    })
}

export function Provider({children}: {children: ReactNode}) {
  return <>{children}</>
}
