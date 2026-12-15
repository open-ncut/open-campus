import {useCallback, useEffect, useId, useRef, useState} from 'react'
import {View} from 'react-native'
import {useLingui} from '@lingui/react/macro'

import {hasPlaybackStarted} from '#/lib/media/video/analytics'
import {atoms as a} from '#/alf'
import {AltBadgeWithDialog} from '#/components/AltBadgeWithDialog'
import {useFullscreen} from '#/components/hooks/useFullscreen'
import {useReportDialogMetadataContext} from '#/components/moderation/ReportDialog/ReportDialogMetadataContext'
import {type VideoEmbedInnerWebProps} from './VideoEmbedInnerWeb.shared'
import {Controls} from './web-controls/VideoControls'
import {type HlsLike} from './web-controls/VideoControls.shared'

export {
  HLSFatalError,
  HLSUnsupportedError,
  VideoNotFoundError,
} from './VideoEmbedInnerWeb.shared'

export function VideoEmbedInnerWeb({
  embed,
  caption,
  active,
  setActive,
  onScreen,
  lastKnownTime,
  onPlaybackStart,
  onPlaybackProgress,
  onPlaybackStateChange,
  onPlaybackEnd,
}: VideoEmbedInnerWebProps) {
  const containerRef = useRef<HTMLDivElement>(null)
  const videoRef = useRef<HTMLVideoElement>(null)
  const hlsRef = useRef<HlsLike | undefined>(undefined)
  const [focused, setFocused] = useState(false)
  const figId = useId()
  const {t: l} = useLingui()
  const [isFullscreen] = useFullscreen(containerRef)
  const isGif = embed.presentation === 'gif'
  const reportDialogMetadata = useReportDialogMetadataContext()
  const playbackStartTrackedRef = useRef(false)

  // send error up to error boundary
  const [error, setError] = useState<Error | null>(null)
  if (error) {
    throw error
  }

  const updateCuePositions = useCallback((controlsVisible?: boolean) => {
    const tracks = videoRef.current?.textTracks
    if (!tracks) return
    const line = controlsVisible ? -4 : -1
    for (let i = 0; i < tracks.length; i++) {
      const cues = tracks[i]?.cues
      if (!cues) continue
      for (let j = 0; j < cues.length; j++) {
        const cue = cues[j] as VTTCue
        if (cue && typeof cue.line !== 'undefined') {
          cue.line = line
        }
      }
    }
  }, [])

  useEffect(() => {
    if (lastKnownTime.current && videoRef.current) {
      videoRef.current.currentTime = lastKnownTime.current
    }
  }, [lastKnownTime])

  useEffect(() => {
    if (!caption) return
    const track = videoRef.current?.querySelector('track')
    if (!track) return
    const positionCues = () => updateCuePositions()
    track.addEventListener('load', positionCues)
    return () => track.removeEventListener('load', positionCues)
  }, [caption, updateCuePositions])

  return (
    <View
      style={[a.flex_1, a.rounded_md, a.overflow_hidden]}
      accessibilityLabel={l`Embedded video player`}
      accessibilityHint="">
      <div ref={containerRef} style={{height: '100%', width: '100%'}}>
        <figure style={{margin: 0, position: 'absolute', inset: 0}}>
          <video
            ref={videoRef}
            src={embed.playlist}
            crossOrigin={caption ? 'anonymous' : undefined}
            poster={embed.thumbnail}
            width={embed.aspectRatio?.width ?? 640}
            height={embed.aspectRatio?.height ?? 360}
            style={{width: '100%', height: '100%', objectFit: 'contain'}}
            playsInline
            preload="metadata"
            muted={embed.presentation === 'gif' || !focused}
            aria-labelledby={embed.alt ? figId : undefined}
            onTimeUpdate={e => {
              const currentTime = e.currentTarget.currentTime
              lastKnownTime.current = currentTime
              onPlaybackProgress(currentTime)
              if (
                !playbackStartTrackedRef.current &&
                hasPlaybackStarted(currentTime)
              ) {
                playbackStartTrackedRef.current = true
                onPlaybackStart(!focused)
              }
              if (
                !isGif &&
                reportDialogMetadata &&
                Number.isFinite(currentTime) &&
                currentTime >= 0
              ) {
                reportDialogMetadata.current.videoTimestampSeconds = currentTime
              }
            }}
            onPlaying={() => onPlaybackStateChange('playing')}
            onError={e =>
              setError(
                new Error('Video playback failed', {
                  cause: e.currentTarget.error,
                }),
              )
            }
            onPause={() => onPlaybackStateChange('paused')}
            onWaiting={() => onPlaybackStateChange('buffering')}
            onCanPlay={() => {
              if (!videoRef.current?.paused) {
                onPlaybackStateChange('playing')
              }
            }}
            onEnded={onPlaybackEnd}
            loop>
            {caption && (
              <track kind="captions" srcLang={caption.lang} src={caption.src} />
            )}
          </video>
          {embed.alt && (
            <figcaption id={figId} style={a.sr_only}>
              {embed.alt}
            </figcaption>
          )}
        </figure>
        {!isFullscreen && !isGif && embed.alt && (
          <AltBadgeWithDialog text={embed.alt} position="top-right" />
        )}
        <Controls
          videoRef={videoRef}
          hlsRef={hlsRef}
          progressive
          active={active}
          setActive={setActive}
          focused={focused}
          setFocused={setFocused}
          hlsLoading={false}
          onScreen={onScreen}
          fullscreenRef={containerRef}
          hasSubtitleTrack={!!caption}
          isGif={isGif}
          altText={embed.alt}
          updateCuePositions={updateCuePositions}
        />
      </div>
    </View>
  )
}
