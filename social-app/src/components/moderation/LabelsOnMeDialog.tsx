import {createLazyDialog} from '#/components/Dialog/LazyDialog'
export type {LabelsOnMeDialogProps} from './LabelsOnMeDialogImpl'
export {useDialogControl as useLabelsOnMeDialogControl} from '#/components/Dialog'

export const LabelsOnMeDialog = createLazyDialog(
  () =>
    import('./LabelsOnMeDialogImpl').then(m => m.LabelsOnMeDialog),
  props => props.control,
)
