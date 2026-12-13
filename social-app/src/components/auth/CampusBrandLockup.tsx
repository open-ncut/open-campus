import {type StyleProp, View, type ViewStyle} from 'react-native'

import {Logo} from '#/view/icons/Logo'
import {Logotype} from '#/view/icons/Logotype'
import {useLogoVariant} from '#/view/icons/useLogoVariant'
import {atoms as a, type TextStyleProp, useTheme} from '#/alf'
import {Text} from '#/components/Typography'
import {OPEN_CAMPUS_CLOSED} from '#/env'

export function CampusBrandLockup({
  logoWidth = 32,
  logoFill,
  allowVariants = false,
  showOpenModeWordmark = true,
  logotypeWidth = 80,
  logotypeTopOffset = 0,
  textStyle,
  style,
}: {
  logoWidth?: number
  logoFill?: string
  allowVariants?: boolean
  showOpenModeWordmark?: boolean
  logotypeWidth?: number
  logotypeTopOffset?: number
  textStyle?: TextStyleProp['style']
  style?: StyleProp<ViewStyle>
}) {
  const t = useTheme()
  const logoVariant = useLogoVariant()
  const kawaii = allowVariants && logoVariant === 'kawaii'

  return (
    <View style={[a.flex_row, a.align_center, a.gap_sm, style]}>
      <Logo
        allowVariants={allowVariants}
        width={kawaii ? 96 : logoWidth}
        fill={logoFill}
      />
      {!kawaii &&
        (OPEN_CAMPUS_CLOSED ? (
          <Text style={[a.text_lg, a.font_bold, t.atoms.text, textStyle]}>
            Open Campus
          </Text>
        ) : showOpenModeWordmark ? (
          <View
            style={
              logotypeTopOffset ? {paddingTop: logotypeTopOffset} : undefined
            }>
            <Logotype width={logotypeWidth} fill={t.atoms.text.color} />
          </View>
        ) : null)}
    </View>
  )
}
