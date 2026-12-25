import {lazy, Suspense, useState} from 'react'
import {useLingui} from '@lingui/react/macro'

import {ArrowShareRight_Stroke2_Corner2_Rounded as ArrowShareRightIcon} from '#/components/icons/ArrowShareRight'
import {
  PostControlButton,
  PostControlButtonIcon,
} from '../PostControlButton'
import {type ShareMenuButtonProps} from './ShareMenuButtonImpl'

const LazyShareMenuButtonImpl = lazy(() =>
  import('./ShareMenuButtonImpl').then(m => ({default: m.ShareMenuButton})),
)

export function ShareMenuButton(props: ShareMenuButtonProps) {
  const {t: l} = useLingui()
  const [requested, setRequested] = useState(false)

  const button = (
    <PostControlButton
      testID="postShareBtn"
      big={props.big}
      hitSlop={props.hitSlop}
      label={l`Open share menu`}
      onPress={() => setRequested(true)}>
      <PostControlButtonIcon icon={ArrowShareRightIcon} />
    </PostControlButton>
  )

  if (!requested) {
    return button
  }

  return (
    <Suspense fallback={button}>
      <LazyShareMenuButtonImpl {...props} autoOpen />
    </Suspense>
  )
}
