import {useEffect} from 'react'
import {toast as sonner,Toaster} from 'sonner'

import {atoms as a} from '#/alf'
import {registerSonner} from '#/components/Toast/webToast'

export function WebToaster() {
  useEffect(() => {
    registerSonner({
      toast: (node, options) => sonner(node, options),
      dismiss: id => sonner.dismiss(id),
    })
  }, [])

  return (
    <Toaster
      position="bottom-left"
      gap={a.gap_sm.gap}
      offset={a.p_xl.padding}
      mobileOffset={a.p_xl.padding}
    />
  )
}
