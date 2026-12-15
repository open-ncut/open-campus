import {type ComponentProps, lazy, Suspense} from 'react'

import {type ShareMenuItems as ShareMenuItemsType} from './ShareMenuItems'

const LazyShareMenuItemsImpl = lazy(() =>
  import('./ShareMenuItems').then(m => ({default: m.ShareMenuItems})),
)

export function ShareMenuItems(
  props: ComponentProps<typeof ShareMenuItemsType>,
) {
  return (
    <Suspense fallback={null}>
      <LazyShareMenuItemsImpl {...props} />
    </Suspense>
  )
}
