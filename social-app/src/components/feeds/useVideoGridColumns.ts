import {useBreakpoints} from '#/alf'

/** Keep feed batching, card widths, and placeholders on the same breakpoint. */
export function useVideoGridColumns() {
  const {gtMobile} = useBreakpoints()
  return gtMobile ? 3 : 2
}
