export type HlsLike = {
  config: {
    maxMaxBufferLength: number
  }
  subtitleTrack: number
}

export type ControlsProps = {
  videoRef: React.RefObject<HTMLVideoElement | null>
  hlsRef: React.RefObject<HlsLike | undefined | null>
  progressive?: boolean
  active: boolean
  setActive: () => void
  focused: boolean
  setFocused: (focused: boolean) => void
  onScreen: boolean
  fullscreenRef: React.RefObject<HTMLDivElement | null>
  hlsLoading: boolean
  hasSubtitleTrack: boolean
  isGif: boolean
  altText?: string
  updateCuePositions: (controlsVisible?: boolean) => void
}
