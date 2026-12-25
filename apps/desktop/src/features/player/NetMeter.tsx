import type { PlayerSnapshot } from '../../services/types'
import { Wifi } from 'lucide-react'

/**
 * Download speed and how much video is buffered ahead, from the player engine. With `always` off it only appears
 * as a warning badge when the buffer runs low, so the player controls stay free of raw telemetry.
 */
export function NetMeter({ s, always = true }: { s: PlayerSnapshot; always?: boolean }) {
  if (!['playing', 'paused', 'buffering'].includes(s.state)) return null
  const bytes = s.netBytesPerSec ?? 0
  const buffered = Math.max(0, (s.bufferedMs ?? 0) / 1000)
  const mbit = (bytes * 8) / 1_000_000
  // Under a few seconds of buffer a hiccup is close; flag it.
  const low = buffered < 4
  if (!always && !low) return null
  const speed = bytes < 1000 ? 'idle' : `${mbit >= 10 ? mbit.toFixed(0) : mbit.toFixed(1)} Mbit/s`
  const peers = s.swarmPeers != null ? `${s.swarmPeers} ${s.swarmPeers === 1 ? 'peer' : 'peers'}` : null
  const label = peers
    ? `Download ${speed}, ${peers}, ${Math.round(buffered)} seconds buffered`
    : `Download ${speed}, ${Math.round(buffered)} seconds buffered`
  return (
    <div
      className={`inline-flex items-center gap-1.5 whitespace-nowrap rounded-md border px-2 py-1 text-[11px] font-medium tabular-nums ${
        low ? 'border-warn/40 bg-warn/10 text-warn' : 'border-white/10 bg-white/[0.05] text-mist'
      }`}
      title="Download speed from the stream's server or swarm, connected peers for torrents, and how much video is already buffered ahead. Idle means the buffer is full enough that nothing is being fetched."
      aria-label={label}
    >
      <Wifi className="h-4 w-4" aria-hidden="true" />
      <span>{speed}</span>
      {peers && (
        <>
          <span className="opacity-50">·</span>
          <span>{peers}</span>
        </>
      )}
      <span className="opacity-50">·</span>
      <span>{buffered < 1 ? '<1s' : `${Math.round(buffered)}s`} buffered</span>
    </div>
  )
}
