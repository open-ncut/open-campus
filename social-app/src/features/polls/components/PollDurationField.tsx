import {ActionSheetIOS, Pressable, View} from 'react-native'
import {useLingui} from '@lingui/react/macro'
import {Picker} from '@react-native-picker/picker'

import {useHaptics} from '#/lib/haptics'
import {atoms as a, useTheme} from '#/alf'
import {ChevronBottom_Stroke2_Corner0_Rounded as ChevronIcon} from '#/components/icons/Chevron'
import * as Menu from '#/components/Menu'
import {Text} from '#/components/Typography'
import {IS_ANDROID, IS_IOS, IS_WEB} from '#/env'

export function PollDurationField({
  label,
  value,
  options,
  onChange,
}: {
  label: string
  value: number
  options: number[]
  onChange: (value: number) => void
}) {
  const t = useTheme()
  const {t: l} = useLingui()
  const haptics = useHaptics()
  const useNativePopup = IS_WEB || IS_ANDROID

  const select = (next: number) => {
    haptics.tap()
    onChange(next)
  }

  const triggerStyle = [
    a.flex_1,
    a.border,
    t.atoms.border_contrast_low,
    a.rounded_sm,
    a.px_sm,
    a.py_sm,
    a.justify_center,
  ]
  const content = (
    <>
      <Text style={[a.text_sm, t.atoms.text_contrast_medium, {lineHeight: 14}]}>
        {label}
      </Text>
      <View style={[a.flex_row, a.align_center, a.justify_between]}>
        <Text style={[a.text_lg, {lineHeight: 20}]}>{value}</Text>
        <ChevronIcon width={14} height={14} fill={t.palette.contrast_500} />
      </View>
    </>
  )

  if (IS_IOS) {
    return (
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${label} ${value}`}
        accessibilityHint={l`Select a poll length`}
        onPress={() =>
          ActionSheetIOS.showActionSheetWithOptions(
            {
              title: label,
              options: [l`Cancel`, ...options.map(String)],
              cancelButtonIndex: 0,
            },
            index => {
              if (index > 0) select(options[index - 1])
            },
          )
        }
        style={triggerStyle}>
        {content}
      </Pressable>
    )
  }

  if (useNativePopup) {
    return (
      <View style={[triggerStyle, a.relative]}>
        <View pointerEvents="none">{content}</View>
        <Picker
          accessibilityLabel={label}
          accessibilityHint={l`Select a poll length`}
          selectedValue={value}
          onValueChange={next => select(Number(next))}
          mode="dropdown"
          style={[a.absolute, a.inset_0, {opacity: 0, zIndex: 1}]}>
          {options.map(option => (
            <Picker.Item key={option} label={String(option)} value={option} />
          ))}
        </Picker>
      </View>
    )
  }

  return (
    <Menu.Root>
      <Menu.Trigger label={`${label} ${value}`}>
        {({props}) => (
          <Pressable {...props} style={triggerStyle}>
            {content}
          </Pressable>
        )}
      </Menu.Trigger>
      <Menu.Outer>
        <Menu.Group>
          {options.map(option => (
            <Menu.Item
              key={option}
              label={`${label} ${option}`}
              onPress={() => select(option)}>
              <Menu.ItemText>{option}</Menu.ItemText>
            </Menu.Item>
          ))}
        </Menu.Group>
      </Menu.Outer>
    </Menu.Root>
  )
}
