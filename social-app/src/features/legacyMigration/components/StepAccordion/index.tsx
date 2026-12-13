import {createContext, useContext} from 'react'
import {View} from 'react-native'
import {useLingui} from '@lingui/react/macro'

import {Expandable} from '#/screens/Notifications/components/NotificationItem/Item/Expandable'
import {atoms as a, useTheme} from '#/alf'
import {Button} from '#/components/Button'
import {StepHeaderContent} from './StepHeaderContent'
import {type StepAccordionItemProps, type StepAccordionRootProps} from './types'

const StepAccordionContext = createContext<{
  activeValue: string
  onValueChange: (value: string) => void
}>({
  activeValue: '',
  onValueChange: () => {},
})
StepAccordionContext.displayName = 'StepAccordionContext'

export function Root({value, onValueChange, children}: StepAccordionRootProps) {
  const t = useTheme()

  return (
    <StepAccordionContext.Provider value={{activeValue: value, onValueChange}}>
      <View
        style={[
          a.w_full,
          a.rounded_md,
          a.border,
          t.atoms.border_contrast_low,
          t.atoms.bg,
          a.overflow_hidden,
        ]}>
        {children}
      </View>
    </StepAccordionContext.Provider>
  )
}

export function Item({
  value,
  stepNumber,
  title,
  summary,
  completed,
  disabled = false,
  showDivider = false,
  children,
}: StepAccordionItemProps) {
  const t = useTheme()
  const {t: l} = useLingui()
  const {activeValue, onValueChange} = useContext(StepAccordionContext)
  const isOpen = activeValue === value

  const canInteract = !disabled && !isOpen

  return (
    <View style={[showDivider && [a.border_t, t.atoms.border_contrast_low]]}>
      <Button
        label={l`Step ${stepNumber}: ${title}`}
        disabled={!canInteract}
        accessibilityState={{expanded: isOpen, disabled}}
        onPress={() => {
          if (canInteract) {
            onValueChange(value)
          }
        }}
        style={[a.w_full]}>
        {({hovered, pressed}) => (
          <View
            style={[
              a.w_full,
              a.px_md,
              a.py_md,
              canInteract && (hovered || pressed)
                ? t.atoms.bg_contrast_25
                : t.atoms.bg,
            ]}>
            <StepHeaderContent
              stepNumber={stepNumber}
              title={title}
              summary={summary}
              isOpen={isOpen}
              completed={completed}
              disabled={disabled}
            />
          </View>
        )}
      </Button>
      <Expandable expanded={isOpen}>
        <View style={[a.px_md, a.pb_md, a.pt_2xs]}>{children}</View>
      </Expandable>
    </View>
  )
}
