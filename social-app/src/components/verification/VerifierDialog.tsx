import {createLazyDialog} from '#/components/Dialog/LazyDialog'

export type {VerifierDialogProps} from './VerifierDialogImpl'
export {useDialogControl} from '#/components/Dialog'

export const VerifierDialog = createLazyDialog(
  () =>
    import('./VerifierDialogImpl').then(m => m.VerifierDialog),
  props => props.control,
)
