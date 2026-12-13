import * as Clipboard from 'expo-clipboard'
import {useLingui} from '@lingui/react/macro'

import {useHaptics} from '#/lib/haptics'
import * as Toast from '#/components/Toast'

export function useCopyToClipboard() {
  const {t: l} = useLingui()
  const haptics = useHaptics()

  return async function copyToClipboard(
    value: string,
    successMessage?: string,
  ): Promise<boolean> {
    try {
      await Clipboard.setStringAsync(value)
      haptics.confirm()
      Toast.show(successMessage ?? l`Copied to clipboard`, {type: 'success'})
      return true
    } catch {
      haptics.error()
      Toast.show(l`Could not copy to clipboard`, {type: 'error'})
      return false
    }
  }
}
