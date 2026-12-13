import {
  createUploadStatsTracker,
  formatEta,
  formatUploadMetricsSummary,
  formatUploadSpeed,
} from './uploadStats'

describe('createUploadStatsTracker', () => {
  it('computes speed and ETA after the minimum sample window', () => {
    let now = 1000
    const track = createUploadStatsTracker(10_000_000, () => now)

    // Too early (< 500ms) -> speed and ETA not reported yet
    now = 1200
    const early = track(0.05)
    expect(early.progress).toBe(0.05)
    expect(early.loadedBytes).toBe(500_000)
    expect(early.bytesPerSecond).toBeNull()
    expect(early.etaSeconds).toBeNull()

    // 1 second elapsed, 1 MB sent -> 1 MB/s, 9s left
    now = 2000
    const steady = track(0.1)
    expect(steady.bytesPerSecond).toBeCloseTo(1_000_000, -2)
    expect(steady.etaSeconds).toBe(9)

    // Complete -> 0s remaining
    now = 11000
    const done = track(1)
    expect(done.progress).toBe(1)
    expect(done.etaSeconds).toBe(0)
  })

  it('resets speed window when progress moves backwards on retry', () => {
    let now = 0
    const track = createUploadStatsTracker(10_000_000, () => now)

    now = 1000
    const beforeRetry = track(0.2)
    expect(beforeRetry.bytesPerSecond).toBeCloseTo(2_000_000, -2)

    // Part fails and drops reported bytes back to 10%
    now = 1500
    const onRetry = track(0.1)
    expect(onRetry.progress).toBe(0.1)
    expect(onRetry.bytesPerSecond).toBeNull()
    expect(onRetry.etaSeconds).toBeNull()

    // Recovers at 1 MB/s over the next second
    now = 2500
    const recovered = track(0.2)
    expect(recovered.bytesPerSecond).toBeCloseTo(1_000_000, -2)
    expect(recovered.etaSeconds).toBe(8)
  })
})

describe('formatters', () => {
  it('formats upload speeds cleanly across units', () => {
    expect(formatUploadSpeed(512)).toBe('512 B/s')
    expect(formatUploadSpeed(820 * 1024)).toBe('820 KB/s')
    expect(formatUploadSpeed(1.46 * 1024 * 1024)).toBe('1.5 MB/s')
  })

  it('formats ETA across seconds, minutes, and hours', () => {
    expect(formatEta(0)).toBe('0s')
    expect(formatEta(18)).toBe('18s')
    expect(formatEta(120)).toBe('2m')
    expect(formatEta(135)).toBe('2m 15s')
    expect(formatEta(3660)).toBe('1h 1m')
  })

  it('builds a concise summary string', () => {
    expect(
      formatUploadMetricsSummary({
        progress: 0.42,
        loadedBytes: 42_000_000,
        totalBytes: 100_000_000,
        bytesPerSecond: 820 * 1024,
        etaSeconds: 70,
      }),
    ).toBe('42% · 820 KB/s · ~1m 10s')

    expect(
      formatUploadMetricsSummary({
        progress: 0.03,
        loadedBytes: 3_000_000,
        totalBytes: 100_000_000,
        bytesPerSecond: null,
        etaSeconds: null,
      }),
    ).toBe('3%')
  })
})
