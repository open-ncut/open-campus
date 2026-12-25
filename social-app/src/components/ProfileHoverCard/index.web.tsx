import {lazy, Suspense, useState} from 'react'
import {View} from 'react-native'

import {atoms as a} from '#/alf'
import {IS_WEB_TOUCH_DEVICE} from '#/env'
import {type ProfileHoverCardProps} from './types'

const LazyProfileHoverCardInner = lazy(() =>
  import('./ProfileHoverCardInner.web').then(m => ({
    default: m.ProfileHoverCardInner,
  })),
)

export function ProfileHoverCard(props: ProfileHoverCardProps) {
  const [mounted, setMounted] = useState(false)
  const [hovering, setHovering] = useState(false)

  if (props.disable || IS_WEB_TOUCH_DEVICE) {
    return props.children
  }

  return (
    <View
      onPointerMove={() => {
        if (!mounted) setMounted(true)
        setHovering(true)
      }}
      onPointerLeave={() => setHovering(false)}
      style={[a.flex_shrink, props.inline && a.inline, props.style]}>
      {mounted ? (
        <Suspense fallback={props.children}>
          <LazyProfileHoverCardInner {...props} initialHovered={hovering} />
        </Suspense>
      ) : (
        props.children
      )}
    </View>
  )
}
