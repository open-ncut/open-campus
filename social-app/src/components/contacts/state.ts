import {type Dispatch, useState} from 'react'

import type * as bsky from '#/types/bsky'

export type Contact = Record<string, unknown>

export type Match = {
  profile: bsky.profile.AnyProfileView
  contact?: Contact
}

export type State = {
  step: '1: phone input'
}

export type Action = {
  type: string
}

const INITIAL_STATE: State = {step: '1: phone input'}
const noopDispatch: Dispatch<Action> = () => {}

export function useFindContactsFlowState(): [State, Dispatch<Action>] {
  const [state] = useState<State>(INITIAL_STATE)
  return [state, noopDispatch]
}
