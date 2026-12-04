import type { PlayerSnapshot } from '../../services/types'
import * as Icon from '../../components/Icons'

/**
 * Download speed and how much video is buffered ahead, from the player engine. With `always` off it only appears
 * as a warning badge when playback actually stalls, so the player controls stay free of raw telemetry.
 */
export function NetMeter({ s, always = true }: { s: PlayerSnapshot; always?: boolean }) {
  if (!['playing', 'paused', 'buffering'].includes(s.state)) return null
  const bytes = s.netBytesPerSec ?? 0
  const buffered = Math.max(0, (s.bufferedMs ?? 0) / 1000)
  const mbit = (bytes * 8) / 1_000_000
  // Under a few seconds of buffer a hiccup is close; flag it.
  const low = buffered < 4
  // Outside the stats view it shows only for a real stall: buffering, or playing with the buffer nearly empty.
  const stalled = s.state === 'buffering' || (s.state === 'playing' && low)
  if (!always && !stalled) return null
  const speed = bytes < 1000 ? 'idle' : `${mbit >= 10 ? mbit.toFixed(0) : mbit.toFixed(1)} Mbit/s`
  return (
    <div
      className={`netmeter${low ? ' low' : ''}`}
      title="Download speed from the stream's server, and how much video is already buffered ahead. Idle means the buffer is full enough that nothing is being fetched."
      aria-label={`Download ${speed}, ${Math.round(buffered)} seconds buffered`}
    >
      <Icon.Wifi />
      <span>{speed}</span>
      <span className="sep">·</span>
      <span>{buffered < 1 ? '<1s' : `${Math.round(buffered)}s`} buffered</span>
    </div>
  )
}
