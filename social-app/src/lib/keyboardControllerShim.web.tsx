import {type ReactNode} from 'react'
import {
  KeyboardAvoidingView,
  ScrollView,
  View,
  type ViewProps,
} from 'react-native'

/**
 * Minimal web implementation of react-native-keyboard-controller. The native
 * package is large and only needed for native keyboard handling; web relies on
 * the browser viewport and React Native Web's own input behavior.
 */
export function KeyboardProvider({children}: {children: ReactNode}) {
  return children
}

export {KeyboardAvoidingView}

export function KeyboardAwareScrollView(props: React.ComponentProps<
  typeof ScrollView
>) {
  return <ScrollView {...props} />
}

export function KeyboardStickyView(props: ViewProps) {
  return <View {...props} />
}

export type KeyboardStickyViewProps = ViewProps

export function KeyboardChatScrollView(props: React.ComponentProps<
  typeof ScrollView
>) {
  return <ScrollView {...props} />
}

export type KeyboardChatScrollViewProps = React.ComponentProps<typeof ScrollView>

export function KeyboardGestureArea(props: ViewProps) {
  return <View {...props} />
}

export const KeyboardEvents = {
  addListener: (_event: string, _listener: () => void) => ({
    remove() {},
  }),
}

const ZERO_SHARED_VALUE = {
  get: () => 0,
  set: () => {},
  addListener: () => {},
  removeListener: () => {},
  modify: () => {},
  value: undefined,
}

export function useReanimatedKeyboardAnimation() {
  return {
    height: ZERO_SHARED_VALUE,
    progress: ZERO_SHARED_VALUE,
  }
}

export function useKeyboardHandler(_handlers?: unknown, _deps?: unknown[]) {
  // no-op on web
}

export const KeyboardController = {
  dismiss: () => {},
  preload: () => {},
  setEnabled: () => {},
  isVisible: () => false,
  state: () => ({isVisible: false, height: 0}),
}
