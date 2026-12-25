import {lazy, Suspense, useState} from 'react'
import {msg} from '@lingui/core/macro'
import {useLingui} from '@lingui/react'

import {useRequireAuth, useSession} from '#/state/session'
import {useTheme} from '#/alf'
import {Repost_Stroke2_Corner2_Rounded as RepostIcon} from '#/components/icons/Repost'
import {useFormatPostStatCount} from '#/components/PostControls/util'
import {
  PostControlButton,
  PostControlButtonIcon,
  PostControlButtonText,
} from './PostControlButton'
import {type RepostButtonProps} from './RepostButtonMenu'

const LazyRepostButtonMenu = lazy(() =>
  import('./RepostButtonMenu').then(m => ({default: m.RepostButtonMenu})),
)

export function RepostButton(props: RepostButtonProps) {
  const t = useTheme()
  const {_: _} = useLingui()
  const {hasSession} = useSession()
  const requireAuth = useRequireAuth()
  const formatPostStatCount = useFormatPostStatCount()
  const [requested, setRequested] = useState(false)

  const button = (
    <PostControlButton
      testID="repostBtn"
      active={props.isReposted}
      activeColor={t.palette.positive_500}
      label={
        props.isReposted
          ? _(
              msg`Undo repost (${props.repostCount || 0} ${
                props.repostCount === 1 ? 'repost' : 'reposts'
              })`,
            )
          : _(
              msg`Repost (${props.repostCount || 0} ${
                props.repostCount === 1 ? 'repost' : 'reposts'
              })`,
            )
      }
      big={props.big}
      onPress={() => {
        if (!hasSession) {
          requireAuth(() => {})
          return
        }
        setRequested(true)
      }}>
      <PostControlButtonIcon icon={RepostIcon} />
      {typeof props.repostCount !== 'undefined' && props.repostCount > 0 && (
        <PostControlButtonText testID="repostCount">
          {formatPostStatCount(props.repostCount)}
        </PostControlButtonText>
      )}
    </PostControlButton>
  )

  if (!requested || !hasSession) {
    return button
  }

  return (
    <Suspense fallback={button}>
      <LazyRepostButtonMenu {...props} autoOpen />
    </Suspense>
  )
}
