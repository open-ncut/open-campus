import {useFonts} from 'expo-font'

/*
 * IMPORTANT: This is unused. Expo statically extracts these fonts.
 *
 * Web uses a Latin/Greek/Cyrillic subset of the variable font. The full
 * InterVariable.woff2 is ~344 KiB while the subset is ~190 KiB; CJK and other
 * scripts fall back to system fonts just as they did before.
 *
 * All used fonts MUST be configured here. Unused fonts can be commented out.
 */
export function DO_NOT_USE() {
  return useFonts({
    InterVariable: require('../../../assets/fonts/inter-web/InterVariable.woff2'),
    'InterVariable-Italic': require('../../../assets/fonts/inter/InterVariable-Italic.woff2'),
  })
}
