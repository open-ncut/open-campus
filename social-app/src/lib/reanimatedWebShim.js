/* oxlint-disable import/no-anonymous-default-export -- mirrors react-native-reanimated's default namespace export. */
import 'react-native-reanimated/lib/module/publicGlobals.js'

import * as Animated from 'react-native-reanimated/lib/module/Animated.js'
import {initializeReanimatedModule} from 'react-native-reanimated/lib/module/initializers.js'
import {ReanimatedModule} from 'react-native-reanimated/lib/module/ReanimatedModule/index.js'

// oxlint-disable-next-line typescript/no-unsafe-call -- untyped JS shim over the package's ESM build.
initializeReanimatedModule(ReanimatedModule)

export default Animated
export {createAnimatedComponent} from 'react-native-reanimated/lib/module/Animated.js'
export {withDelay} from 'react-native-reanimated/lib/module/animation/delay.js'
export {withRepeat} from 'react-native-reanimated/lib/module/animation/repeat.js'
export {withSequence} from 'react-native-reanimated/lib/module/animation/sequence.js'
export {
  Reanimated3DefaultSpringConfig,
  withSpring,
} from 'react-native-reanimated/lib/module/animation/spring/index.js'
export {withTiming} from 'react-native-reanimated/lib/module/animation/timing.js'
export {
  cancelAnimation,
  defineAnimation,
} from 'react-native-reanimated/lib/module/animation/util.js'
export {ReduceMotion} from 'react-native-reanimated/lib/module/commonTypes.js'
export {LayoutAnimationConfig} from 'react-native-reanimated/lib/module/component/LayoutAnimationConfig.js'
export {Easing} from 'react-native-reanimated/lib/module/Easing.js'
export {useAnimatedProps} from 'react-native-reanimated/lib/module/hook/useAnimatedProps.js'
export {useAnimatedReaction} from 'react-native-reanimated/lib/module/hook/useAnimatedReaction.js'
export {useAnimatedRef} from 'react-native-reanimated/lib/module/hook/useAnimatedRef.js'
export {useAnimatedScrollHandler} from 'react-native-reanimated/lib/module/hook/useAnimatedScrollHandler.js'
export {useAnimatedStyle} from 'react-native-reanimated/lib/module/hook/useAnimatedStyle.js'
export {useDerivedValue} from 'react-native-reanimated/lib/module/hook/useDerivedValue.js'
export {useEvent} from 'react-native-reanimated/lib/module/hook/useEvent.js'
export {useFrameCallback} from 'react-native-reanimated/lib/module/hook/useFrameCallback.js'
export {useHandler} from 'react-native-reanimated/lib/module/hook/useHandler.js'
export {useReducedMotion} from 'react-native-reanimated/lib/module/hook/useReducedMotion.js'
export {useScrollOffset} from 'react-native-reanimated/lib/module/hook/useScrollOffset.js'
export {useSharedValue} from 'react-native-reanimated/lib/module/hook/useSharedValue.js'
export {interpolateColor} from 'react-native-reanimated/lib/module/interpolateColor.js'
export {
  clamp,
  Extrapolation,
  interpolate,
} from 'react-native-reanimated/lib/module/interpolation.js'
export {Keyframe} from 'react-native-reanimated/lib/module/layoutReanimation/animationBuilder/Keyframe.js'
export {
  FadeIn,
  FadeInDown,
  FadeInUp,
  FadeOut,
  FadeOutDown,
  FadeOutUp,
} from 'react-native-reanimated/lib/module/layoutReanimation/defaultAnimations/Fade.js'
export {
  SlideInDown,
  SlideInLeft,
  SlideInRight,
  SlideOutDown,
  SlideOutLeft,
  SlideOutRight,
} from 'react-native-reanimated/lib/module/layoutReanimation/defaultAnimations/Slide.js'
export {
  ZoomIn,
  ZoomOut,
} from 'react-native-reanimated/lib/module/layoutReanimation/defaultAnimations/Zoom.js'
export {LinearTransition} from 'react-native-reanimated/lib/module/layoutReanimation/defaultTransitions/LinearTransition.js'
export {measure} from 'react-native-reanimated/lib/module/platformFunctions/measure.js'
export {scrollTo} from 'react-native-reanimated/lib/module/platformFunctions/scrollTo.js'
export {setNativeProps} from 'react-native-reanimated/lib/module/platformFunctions/setNativeProps.js'
