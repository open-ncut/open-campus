import Animated, {useAnimatedStyle, withTiming} from 'react-native-reanimated'

import {useHideBottomBarBorder} from '#/lib/hooks/useHideBottomBarBorder'
import {useMinimalShellMode} from '#/state/shell/minimal-mode'
import {atoms as a, useTheme} from '#/alf'

export function BottomBarBackground() {
  const t = useTheme()
  const hideBorder = useHideBottomBarBorder()
  const {translucentFooter} = useMinimalShellMode()
  const fade = useAnimatedStyle(() => ({
    opacity: withTiming(translucentFooter.get() ? 0.32 : 1, {duration: 180}),
  }))

  return (
    <Animated.View
      pointerEvents="none"
      style={[
        a.absolute,
        a.inset_0,
        t.atoms.bg,
        !hideBorder && [a.border_t, t.atoms.border_contrast_low],
        fade,
      ]}
    />
  )
}
