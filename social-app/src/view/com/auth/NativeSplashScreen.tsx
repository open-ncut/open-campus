import Animated, {FadeIn, FadeOut} from 'react-native-reanimated'

import {atoms as a} from '#/alf'
import {CampusSplashLanding} from '#/components/auth/CampusSplashLanding'

export function NativeSplashScreen({
  onDismiss,
  onPressSignin,
  onPressCreateAccount,
}: {
  onDismiss?: () => void
  onPressSignin: () => void
  onPressCreateAccount: () => void
}) {
  return (
    <Animated.View
      entering={FadeIn.duration(90)}
      exiting={FadeOut.duration(90)}
      style={[a.flex_1]}>
      <CampusSplashLanding
        onDismiss={onDismiss}
        onPressSignin={onPressSignin}
        onPressCreateAccount={onPressCreateAccount}
      />
    </Animated.View>
  )
}
