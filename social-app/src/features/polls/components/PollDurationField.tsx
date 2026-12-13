import {Pressable, View} from 'react-native'
import {useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import {atoms as a, useTheme, web} from '#/alf'
import {ChevronBottom_Stroke2_Corner0_Rounded as ChevronIcon} from '#/components/icons/Chevron'
import * as Select from '#/components/Select'
import {Text} from '#/components/Typography'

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

  const items = options.map(option => ({
    label: String(option),
    value: String(option),
  }))

  const handleValueChange = (next: string) => {
    const parsed = Number(next)
    if (Number.isNaN(parsed)) return
    haptics.tap()
    onChange(parsed)
  }

  return (
    <Select.Root value={String(value)} onValueChange={handleValueChange}>
      <Select.Trigger label={`${label} ${value}`}>
        {({props, state}) => (
          <Pressable
            {...props}
            accessibilityRole="button"
            accessibilityHint={l`Select a poll length`}
            style={[
              a.flex_1,
              a.border,
              a.rounded_xs,
              a.px_sm,
              a.py_sm,
              a.justify_center,
              a.gap_2xs,
              t.atoms.bg_contrast_50,
              t.atoms.border_contrast_low,
              state.hovered && t.atoms.border_contrast_medium,
              (state.focused || state.pressed) && {
                backgroundColor: t.palette.primary_25,
                borderColor: t.palette.primary_500,
              },
            ]}>
            <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
              {label}
            </Text>
            <View style={[a.flex_row, a.align_center, a.justify_between]}>
              <Text
                style={[
                  a.text_md,
                  a.font_semi_bold,
                  {fontVariant: ['tabular-nums']},
                ]}>
                {value}
              </Text>
              <ChevronIcon
                width={14}
                height={14}
                fill={t.palette.contrast_500}
              />
            </View>
          </Pressable>
        )}
      </Select.Trigger>
      <Select.Content
        label={label}
        items={items}
        renderItem={item => (
          <Select.Item
            key={item.value}
            value={item.value}
            label={`${label} ${item.label}`}
            style={web([a.pointer])}>
            <Select.ItemIndicator />
            <Select.ItemText>{item.label}</Select.ItemText>
          </Select.Item>
        )}
      />
    </Select.Root>
  )
}
