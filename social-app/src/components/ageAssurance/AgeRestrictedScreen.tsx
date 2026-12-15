import {type ReactNode} from 'react'

export function AgeRestrictedScreen({
  children,
}: {
  children: ReactNode
  screenTitle?: string
  infoText?: string
  rightHeaderSlot?: ReactNode
}) {
  return <>{children}</>
}
