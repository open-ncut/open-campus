import {createLazyDialog} from '#/components/Dialog/LazyDialog'
export type {ModerationDetailsDialogProps} from './ModerationDetailsDialogImpl'
export {useDialogControl as useModerationDetailsDialogControl} from '#/components/Dialog'

export const ModerationDetailsDialog = createLazyDialog(
  () =>
    import('./ModerationDetailsDialogImpl').then(m => m.ModerationDetailsDialog),
  props => props.control,
)
