import {lazy, Suspense, useState} from 'react'
import {useLingui} from '@lingui/react/macro'

import {DotGrid3x1_Stroke2_Corner0_Rounded as DotsHorizontal} from '#/components/icons/DotGrid'
import {
  PostControlButton,
  PostControlButtonIcon,
} from '../PostControlButton'
import {type PostMenuButtonProps} from './PostMenuButtonImpl'

const LazyPostMenuButtonImpl = lazy(() =>
  import('./PostMenuButtonImpl').then(m => ({default: m.PostMenuButton})),
)

export function PostMenuButton(props: PostMenuButtonProps) {
  const {t: l} = useLingui()
  const [requested, setRequested] = useState(false)

  const button = (
    <PostControlButton
      testID={props.testID}
      big={props.big}
      hitSlop={props.hitSlop}
      label={l`Open post options menu`}
      onPress={() => setRequested(true)}>
      <PostControlButtonIcon icon={DotsHorizontal} />
    </PostControlButton>
  )

  if (!requested) {
    return button
  }

  return (
    <Suspense fallback={button}>
      <LazyPostMenuButtonImpl {...props} autoOpen />
    </Suspense>
  )
}
