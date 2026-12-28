import {useRef, useState} from 'react'
import {type LayoutChangeEvent} from 'react-native'

export type TextCollapse = {over: number; to: number}

/**
 * Renders text unclamped, then clamps it to `collapse.to` lines once its
 * measured height exceeds `collapse.over` lines. A width change unclamps to
 * measure again.
 */
export function useTextCollapse({
  collapse,
  lineHeight,
  bottomInset = 0,
  onLayout,
  onChange,
}: {
  collapse?: TextCollapse
  lineHeight: number
  bottomInset?: number
  onLayout?: (e: LayoutChangeEvent) => void
  onChange?: (collapsed: boolean) => void
}) {
  const [collapsed, setCollapsed] = useState(false)
  const width = useRef(0)

  function update(next: boolean) {
    if (next === collapsed) return
    setCollapsed(next)
    onChange?.(next)
  }

  function handleLayout(e: LayoutChangeEvent) {
    onLayout?.(e)
    if (!collapse) return
    const {layout} = e.nativeEvent
    const widthChanged = width.current !== 0 && width.current !== layout.width
    width.current = layout.width
    if (collapsed) {
      // Clamped height says nothing about the full text; only re-measure on resize.
      if (widthChanged) update(false)
      return
    }
    // Cut halfway between `over` and `over + 1` lines so rounding can't flip it.
    update(layout.height - bottomInset > lineHeight * (collapse.over + 0.5))
  }

  return {
    numberOfLines: collapse && collapsed ? collapse.to : undefined,
    onLayout: collapse || onLayout ? handleLayout : undefined,
  }
}
