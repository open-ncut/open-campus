import {createLazyDialog} from '#/components/Dialog/LazyDialog'

export type {VerificationsDialogProps} from './VerificationsDialogImpl'
export {useDialogControl} from '#/components/Dialog'

export const VerificationsDialog = createLazyDialog(
  () =>
    import('./VerificationsDialogImpl').then(m => m.VerificationsDialog),
  props => props.control,
)
