import {useRef, useState} from 'react'
import {type LayoutChangeEvent} from 'react-native'

const COLLAPSE_THRESHOLD_LINES = 10
const PREVIEW_LINES = 8

/**
 * Renders the text unclamped first; once its measured height exceeds
 * COLLAPSE_THRESHOLD_LINES lines, clamps it to PREVIEW_LINES lines.
 * A width change unclamps to measure again.
 */
export function useFeedPostPreview({
  lineHeight,
  bottomInset = 0,
}: {
  lineHeight: number
  bottomInset?: number
}) {
  const [expanded, setExpanded] = useState(false)
  const [truncated, setTruncated] = useState(false)
  const width = useRef(0)

  function onLayout({nativeEvent: {layout}}: LayoutChangeEvent) {
    const widthChanged = width.current !== 0 && width.current !== layout.width
    width.current = layout.width
    if (truncated) {
      // Clamped height says nothing about the full text; only re-measure on resize.
      if (widthChanged) setTruncated(false)
      return
    }
    // Half a line of tolerance absorbs rounding and taller emoji glyphs.
    setTruncated(
      layout.height - bottomInset >
        lineHeight * (COLLAPSE_THRESHOLD_LINES + 0.5),
    )
  }

  return {
    showMore: truncated && !expanded,
    expand: () => setExpanded(true),
    textProps: expanded
      ? {}
      : {numberOfLines: truncated ? PREVIEW_LINES : undefined, onLayout},
  }
}
