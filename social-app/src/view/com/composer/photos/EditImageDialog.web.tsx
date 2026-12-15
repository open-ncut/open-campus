import {createLazyDialog} from '#/components/Dialog/LazyDialog'
import {type EditImageDialogProps} from './EditImageDialog.shared'

export type {EditImageDialogProps} from './EditImageDialog.shared'

function useEditImageDialogControl(props: EditImageDialogProps) {
  return props.control
}

export const EditImageDialog = createLazyDialog(
  () => import('./EditImageDialogImpl.web').then(m => m.EditImageDialog),
  useEditImageDialogControl,
)
