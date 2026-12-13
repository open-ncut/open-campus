export type UploadMetrics = {
  /** Real upload fraction in [0, 1]. */
  progress: number
  /** Bytes uploaded so far (clamped to [0, totalBytes]). */
  loadedBytes: number
  /** Total video bytes to upload. */
  totalBytes: number
  /** Smoothed upload speed in bytes/sec, or null until enough data is observed. */
  bytesPerSecond: number | null
  /** Estimated remaining seconds, or null until speed is available. */
  etaSeconds: number | null
}

type Sample = {
  timeMs: number
  bytes: number
}

const WINDOW_MS = 5000
const MIN_SAMPLE_WINDOW_MS = 500
const EWMA_ALPHA = 0.3

/**
 * Tracks real upload progress, smoothed speed (sliding window + EWMA), and ETA.
 * Resets the speed window if bytes move backwards (e.g. when a part retries).
 */
export function createUploadStatsTracker(
  totalBytes: number,
  now: () => number = () => Date.now(),
) {
  const safeTotal = Math.max(0, totalBytes)
  const samples: Sample[] = [{timeMs: now(), bytes: 0}]
  let smoothedBps: number | null = null
  let lastBytes = 0

  return function update(rawProgress: number): UploadMetrics {
    const progress = Number.isFinite(rawProgress)
      ? Math.min(1, Math.max(0, rawProgress))
      : 0
    const loadedBytes = Math.round(progress * safeTotal)
    const t = now()

    if (loadedBytes < lastBytes) {
      // Part retry reduced aggregated bytes; reset speed window so we don't
      // compute a negative or stale speed.
      samples.length = 0
      samples.push({timeMs: t, bytes: loadedBytes})
      smoothedBps = null
    } else if (loadedBytes > lastBytes) {
      samples.push({timeMs: t, bytes: loadedBytes})
      // Keep one anchor sample just outside or at the edge of WINDOW_MS.
      while (samples.length > 2 && t - samples[1].timeMs >= WINDOW_MS) {
        samples.shift()
      }
      const oldest = samples[0]
      const dtMs = t - oldest.timeMs
      const dBytes = loadedBytes - oldest.bytes
      if (dtMs >= MIN_SAMPLE_WINDOW_MS && dBytes > 0) {
        const instantBps = (dBytes * 1000) / dtMs
        smoothedBps =
          smoothedBps === null
            ? instantBps
            : EWMA_ALPHA * instantBps + (1 - EWMA_ALPHA) * smoothedBps
      }
    }
    lastBytes = loadedBytes

    const remainingBytes = Math.max(0, safeTotal - loadedBytes)
    const etaSeconds =
      remainingBytes === 0
        ? 0
        : smoothedBps !== null && smoothedBps > 0
          ? Math.ceil(remainingBytes / smoothedBps)
          : null

    return {
      progress,
      loadedBytes,
      totalBytes: safeTotal,
      bytesPerSecond: smoothedBps,
      etaSeconds,
    }
  }
}

export function formatUploadSpeed(bytesPerSecond: number): string {
  if (!Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) {
    return '0 B/s'
  }
  if (bytesPerSecond < 1024) {
    return `${Math.round(bytesPerSecond)} B/s`
  }
  if (bytesPerSecond < 1024 * 1024) {
    return `${Math.round(bytesPerSecond / 1024)} KB/s`
  }
  return `${(bytesPerSecond / (1024 * 1024)).toFixed(1)} MB/s`
}

export function formatEta(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return '0s'
  }
  const total = Math.ceil(seconds)
  if (total < 60) {
    return `${total}s`
  }
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  const secs = total % 60
  if (hours > 0) {
    return minutes > 0 ? `${hours}h ${minutes}m` : `${hours}h`
  }
  return secs > 0 ? `${minutes}m ${secs}s` : `${minutes}m`
}

export function formatUploadMetricsSummary(metrics: UploadMetrics): string {
  const percent = Math.round(metrics.progress * 100)
  const parts = [`${percent}%`]
  if (metrics.bytesPerSecond !== null && metrics.bytesPerSecond > 0) {
    parts.push(formatUploadSpeed(metrics.bytesPerSecond))
  }
  if (metrics.etaSeconds !== null && metrics.etaSeconds > 0) {
    parts.push(`~${formatEta(metrics.etaSeconds)}`)
  }
  return parts.join(' · ')
}
