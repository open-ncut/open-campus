import {type ReactNode} from 'react'
import {
  type Insets,
  Pressable,
  type StyleProp,
  type ViewStyle,
} from 'react-native'

import {atoms as a} from '#/alf'
import {useInteractionState} from '#/components/hooks/useInteractionState'

/**
 * Vertical-only slop keeps the 20px inline rows comfortable to tap without
 * overlapping neighbouring controls in the same row.
 */
export const TRANSLATION_CONTROL_HIT_SLOP = {top: 10, bottom: 10} as const

/**
 * Small pressable used by the X-style translation links and icon buttons.
 * Stops the press from bubbling into a tappable post card wrapping the text.
 */
export function TranslationButton({
  label,
  onPress,
  children,
  style,
  hoverStyle,
  testID,
  pressed,
  hitSlop = TRANSLATION_CONTROL_HIT_SLOP,
  accessibilityHint,
}: {
  label: string
  onPress: () => void
  children: ReactNode
  style?: StyleProp<ViewStyle>
  hoverStyle?: StyleProp<ViewStyle>
  testID?: string
  pressed?: boolean
  hitSlop?: number | Insets
  accessibilityHint?: string
}) {
  const {
    state: hovered,
    onIn: onHoverIn,
    onOut: onHoverOut,
  } = useInteractionState()
  const {state: focused, onIn: onFocus, onOut: onBlur} = useInteractionState()

  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityHint={accessibilityHint}
      accessibilityState={
        pressed !== undefined ? {selected: pressed} : undefined
      }
      aria-pressed={pressed}
      testID={testID}
      hitSlop={hitSlop}
      onHoverIn={onHoverIn}
      onHoverOut={onHoverOut}
      onFocus={onFocus}
      onBlur={onBlur}
      onPress={event => {
        event?.preventDefault?.()
        event?.stopPropagation?.()
        onPress()
      }}
      style={[
        a.flex_row,
        a.align_center,
        style,
        (hovered || focused) && hoverStyle,
      ]}>
      {children}
    </Pressable>
  )
}
