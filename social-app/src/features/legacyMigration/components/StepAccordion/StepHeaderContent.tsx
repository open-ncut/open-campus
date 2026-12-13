import {View} from 'react-native'
import {Trans} from '@lingui/react/macro'

import {atoms as a, useTheme} from '#/alf'
import {Check_Stroke2_Corner0_Rounded as CheckIcon} from '#/components/icons/Check'
import {ChevronBottom_Stroke2_Corner0_Rounded as ChevronDownIcon} from '#/components/icons/Chevron'
import {Text} from '#/components/Typography'

export function StepHeaderContent({
  stepNumber,
  title,
  summary,
  isOpen,
  completed,
  disabled,
}: {
  stepNumber: number
  title: string
  summary?: string
  isOpen: boolean
  completed?: boolean
  disabled?: boolean
}) {
  const t = useTheme()
  const canRollback = !isOpen && !disabled

  return (
    <View
      style={[
        a.w_full,
        a.flex_row,
        a.align_center,
        a.justify_between,
        a.gap_sm,
      ]}>
      <View style={[a.flex_row, a.align_center, a.gap_sm, a.flex_1]}>
        <View
          style={[
            a.align_center,
            a.justify_center,
            a.rounded_full,
            {width: 24, height: 24},
            completed && !isOpen
              ? {backgroundColor: t.palette.primary_500}
              : isOpen
                ? {backgroundColor: t.palette.primary_500}
                : t.atoms.bg_contrast_50,
          ]}>
          {completed && !isOpen ? (
            <CheckIcon size="xs" fill={t.palette.white} />
          ) : (
            <Text
              style={[
                a.text_xs,
                a.font_bold,
                isOpen
                  ? {color: t.palette.white}
                  : disabled
                    ? t.atoms.text_contrast_low
                    : t.atoms.text_contrast_medium,
              ]}>
              {stepNumber}
            </Text>
          )}
        </View>

        <View style={[a.flex_1, a.gap_2xs]}>
          <Text
            style={[
              a.text_md,
              isOpen || completed ? a.font_semi_bold : a.font_medium,
              disabled ? t.atoms.text_contrast_low : t.atoms.text,
            ]}
            numberOfLines={1}>
            {title}
          </Text>
          {!isOpen && summary ? (
            <Text
              style={[a.text_xs, t.atoms.text_contrast_medium]}
              numberOfLines={1}>
              {summary}
            </Text>
          ) : null}
        </View>
      </View>

      {canRollback && (
        <View style={[a.flex_row, a.align_center, a.gap_2xs]}>
          <Text style={[a.text_xs, t.atoms.text_contrast_medium]}>
            <Trans>Back</Trans>
          </Text>
          <ChevronDownIcon size="xs" style={[t.atoms.text_contrast_medium]} />
        </View>
      )}
    </View>
  )
}
