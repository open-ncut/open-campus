export type StepAccordionRootProps = {
  value: string
  onValueChange: (value: string) => void
  children: React.ReactNode
}

export type StepAccordionItemProps = {
  value: string
  stepNumber: number
  title: string
  summary?: string
  completed?: boolean
  disabled?: boolean
  showDivider?: boolean
  children: React.ReactNode
}
