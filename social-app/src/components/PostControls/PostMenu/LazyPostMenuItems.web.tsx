import {type ComponentProps, lazy, Suspense} from 'react'

import {type PostMenuItems as PostMenuItemsType} from './PostMenuItems'

const LazyPostMenuItemsImpl = lazy(() =>
  import('./PostMenuItems').then(m => ({default: m.PostMenuItems})),
)

export function PostMenuItems(props: ComponentProps<typeof PostMenuItemsType>) {
  return (
    <Suspense fallback={null}>
      <LazyPostMenuItemsImpl {...props} />
    </Suspense>
  )
}
