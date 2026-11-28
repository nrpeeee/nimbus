import { Suspense, lazy, useEffect, useState } from 'react'
import { api, inTauri } from '../../services/api'
import type { PlaybackStats, PlayerSnapshot } from '../../services/types'

// The report dialog is only opened when something went wrong; keep it out of the player's bundle.
const ReportDialog = lazy(() => import('../../app/ReportDialog').then((m) => ({ default: m.ReportDialog })))

const mbit = (bps: number) => (bps >= 1_000_000 ? `${(bps / 1_000_000).toFixed(1)} Mbit/s` : `${Math.round(bps / 1000)} kbit/s`)

/** How the picture is encoded, from the transfer function mpv reports. */
function picture(gamma?: string | null): string | null {
  if (!gamma) return null
  if (gamma === 'pq') return 'HDR (PQ)'
  if (gamma === 'hlg') return 'HDR (HLG)'
  return 'SDR'
}

function rows(st: PlaybackStats | null, s: PlayerSnapshot): [string, string][] {
  if (!st) return []
  const out: [string, string | null][] = [
    ['Decoder', st.hwdec ? (st.hwdec === 'no' ? 'Software' : `Hardware (${st.hwdec})`) : null],
    ['Video', st.videoCodec ? [st.videoCodec, st.width && st.height ? `${st.width}×${st.height}` : null].filter(Boolean).join(' ') : null],
    ['Picture', picture(st.gamma)],
    ['Frame rate', st.fps ? `${st.fps.toFixed(3).replace(/\.?0+$/, '')} fps${st.displayFps ? ` (showing ${st.displayFps.toFixed(1)})` : ''}` : null],
    ['Video bitrate', st.videoBitrate ? mbit(st.videoBitrate) : null],
    ['Audio', st.audioCodec ? `${st.audioCodec}${st.audioBitrate ? ` ${mbit(st.audioBitrate)}` : ''}` : null],
    ['Channels', st.audioChannels ? `${st.audioChannels}${st.audioOutChannels && st.audioOutChannels !== st.audioChannels ? ` → ${st.audioOutChannels}` : ''}` : null],
    ['Dropped frames', st.droppedFrames != null ? `${st.droppedFrames} output · ${st.decoderDroppedFrames ?? 0} decoder` : null],
    ['Network', (s.netBytesPerSec ?? 0) > 1000 ? mbit((s.netBytesPerSec ?? 0) * 8) : 'idle'],
    ['Buffered', `${Math.round((s.bufferedMs ?? 0) / 1000)} s`],
    ['Output', st.videoOutput ?? null],
    ['Container', st.container ?? null],
  ]
  return out.filter((r): r is [string, string] => r[1] != null)
}

/** Live playback details, for working out why something stutters or looks wrong. Toggle with I. */
export function StatsPanel({ s }: { s: PlayerSnapshot }) {
  const [st, setSt] = useState<PlaybackStats | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const [reportOpen, setReportOpen] = useState(false)
  const [saved, setSaved] = useState(false)
  useEffect(() => {
    let live = true
    let timer: number | undefined
    // The next read is scheduled when this one is back, so a stalled player can't pile requests up.
    const tick = () =>
      api
        .playerStats()
        .then((x) => {
          if (!live) return
          setSt(x)
          setProblem(x ? null : 'The player reported no stats (is it still starting?)')
        })
        .catch((e) => live && setProblem(`Couldn't read stats: ${(e as { message?: string })?.message ?? String(e)}`))
        .finally(() => {
          if (live) timer = window.setTimeout(tick, 1000)
        })
    tick()
    return () => {
      live = false
      window.clearTimeout(timer)
    }
  }, [])
  const list = rows(st, s)
  const dropping = (st?.droppedFrames ?? 0) + (st?.decoderDroppedFrames ?? 0) > 0
  return (
    <div className="vo-stats" role="status" aria-label="Playback statistics" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
      <h3>Playback stats</h3>
      {list.length === 0 ? (
        <p className="muted">{problem ?? 'Waiting for the first frame…'}</p>
      ) : (
        <dl>
          {list.map(([k, v]) => (
            <div key={k} className={k === 'Dropped frames' && dropping ? 'warn' : undefined}>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          ))}
        </dl>
      )}
      <div className="stats-actions">
        <button className="btn sm" onClick={() => setReportOpen(true)}>Report a problem…</button>
        {saved && inTauri && (
          <>
            <button className="btn sm ghost" onClick={() => api.openDiagnosticReport(false).catch(() => {})}>Open</button>
            <button className="btn sm ghost" onClick={() => api.openDiagnosticReport(true).catch(() => {})}>Folder</button>
          </>
        )}
      </div>
      {reportOpen && <Suspense fallback={null}><ReportDialog onClose={() => setReportOpen(false)} onSaved={() => setSaved(true)} /></Suspense>}
    </div>
  )
}
