import {useRef, useState} from 'react'
import {type LayoutChangeEvent, type TextLayoutEvent} from 'react-native'

import {IS_WEB} from '#/env'

const PREVIEW_LINES = 8

export function useFeedPostPreview() {
  const [expanded, setExpanded] = useState(false)
  const [truncated, setTruncated] = useState(false)
  const width = useRef(0)

  function onLayout({nativeEvent}: LayoutChangeEvent) {
    if (IS_WEB) {
      // React Native Web exposes the clamped text element on the layout event.
      const {target} = nativeEvent as typeof nativeEvent & {target: HTMLElement}
      // Firefox can report one extra pixel even when every line fits.
      setTruncated(target.scrollHeight > target.clientHeight + 1)
    } else {
      const nextWidth = nativeEvent.layout.width
      if (truncated && width.current && width.current !== nextWidth) {
        setTruncated(false)
      }
      width.current = nextWidth
    }
  }

  function onTextLayout({nativeEvent}: TextLayoutEvent) {
    setTruncated(nativeEvent.lines.length > PREVIEW_LINES)
  }

  // iOS only reports visible lines. Probe one extra line before clamping.
  const measuring = !IS_WEB && !truncated
  return {
    showMore: truncated && !expanded,
    expand: () => setExpanded(true),
    textProps: expanded
      ? {}
      : {
          numberOfLines: measuring ? PREVIEW_LINES + 1 : PREVIEW_LINES,
          onLayout,
          onTextLayout: measuring ? onTextLayout : undefined,
        },
  }
}
