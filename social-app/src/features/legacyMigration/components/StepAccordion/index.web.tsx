import {createContext, useContext} from 'react'
import {View} from 'react-native'
import {Accordion} from 'radix-ui'

import {Expandable} from '#/screens/Notifications/components/NotificationItem/Item/Expandable'
import {atoms as a, flattenToCSS, useTheme} from '#/alf'
import {useInteractionState} from '#/components/hooks/useInteractionState'
import {StepHeaderContent} from './StepHeaderContent'
import {type StepAccordionItemProps, type StepAccordionRootProps} from './types'

const StepAccordionContext = createContext<{
  activeValue: string
}>({
  activeValue: '',
})
StepAccordionContext.displayName = 'StepAccordionContext'

export function Root({value, onValueChange, children}: StepAccordionRootProps) {
  const t = useTheme()

  return (
    <StepAccordionContext.Provider value={{activeValue: value}}>
      <Accordion.Root
        type="single"
        value={value}
        collapsible={false}
        onValueChange={next => {
          if (next) {
            onValueChange(next)
          }
        }}>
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
      </Accordion.Root>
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
  const {activeValue} = useContext(StepAccordionContext)
  const isOpen = activeValue === value
  const {
    state: hovered,
    onIn: onMouseEnter,
    onOut: onMouseLeave,
  } = useInteractionState()
  const {state: focused, onIn: onFocus, onOut: onBlur} = useInteractionState()

  const canInteract = !disabled && !isOpen

  return (
    <Accordion.Item
      value={value}
      disabled={disabled}
      style={flattenToCSS([
        showDivider && [
          a.border_t,
          t.atoms.border_contrast_low,
          {borderTopStyle: 'solid' as const},
        ],
      ])}>
      <Accordion.Header style={{margin: 0}}>
        <Accordion.Trigger
          onMouseEnter={onMouseEnter}
          onMouseLeave={onMouseLeave}
          onFocus={onFocus}
          onBlur={onBlur}
          style={flattenToCSS([
            a.w_full,
            a.flex,
            a.align_center,
            a.px_md,
            a.py_md,
            {
              backgroundColor:
                canInteract && (hovered || focused)
                  ? t.atoms.bg_contrast_25.backgroundColor
                  : 'transparent',
              borderWidth: 0,
              fontFamily: 'inherit',
              textAlign: 'left',
              outline: 0,
              cursor: canInteract ? 'pointer' : 'default',
            },
          ])}>
          <StepHeaderContent
            stepNumber={stepNumber}
            title={title}
            summary={summary}
            isOpen={isOpen}
            completed={completed}
            disabled={disabled}
          />
        </Accordion.Trigger>
      </Accordion.Header>
      <Accordion.Content forceMount>
        <Expandable expanded={isOpen}>
          <View style={[a.px_md, a.pb_md, a.pt_2xs]}>{children}</View>
        </Expandable>
      </Accordion.Content>
    </Accordion.Item>
  )
}
