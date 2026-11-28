// The player's quality menu: the other sources of the title that is playing, one per resolution (480p up to 4K),
// so the picture quality can be changed without leaving the player. Picking one restarts at the same position.
import { useEffect, useState, type HTMLAttributes } from 'react'
import { api } from '../../services/api'
import { fmtSize, resolutionLabel } from '../../services/format'
import type { NowPlayingInfo, RankedStream } from '../../services/types'
import { Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'

const ORDER = ['2160p', '1080p', '720p', '480p'] as const

interface Choice {
  key: string
  label: string
  detail: string
  stream: RankedStream
  current: boolean
}

function detail(r: RankedStream): string {
  return [r.stream.providerName, fmtSize(r.quality.sizeBytes), r.quality.dolbyVision ? 'Dolby Vision' : r.quality.hdr ? 'HDR' : null]
    .filter(Boolean)
    .join(' · ')
}

/** One source per resolution, best first. The playing source stands for its own resolution. */
export function choicesFor(streams: RankedStream[], currentId: string): Choice[] {
  const out: Choice[] = []
  const groups: (string | null)[] = [...ORDER, null]
  for (const g of groups) {
    const inGroup = streams.filter((s) => s.playable && (s.quality.resolution ?? null) === g)
    if (inGroup.length === 0) continue
    const current = inGroup.find((s) => s.id === currentId)
    const pick = current ?? inGroup[0]
    if (!pick) continue
    out.push({ key: g ?? 'other', label: g ? (resolutionLabel(g) ?? g) : 'Other', detail: detail(pick), stream: pick, current: !!current })
  }
  return out
}

export function QualityPicker({ np, positionMs, onClose, fail, controlsProps }: {
  np: NowPlayingInfo
  positionMs: number
  onClose: () => void
  fail: (e: unknown) => void
  controlsProps: HTMLAttributes<HTMLElement>
}) {
  const [streams, setStreams] = useState<RankedStream[] | null>(null)
  const [error, setError] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)

  useEffect(() => {
    let live = true
    api
      .streams({ mediaType: np.summary.mediaType, id: np.summary.id, videoId: np.videoId ?? null })
      .then((v) => live && setStreams(v.streams))
      .catch(() => live && setError(true))
    return () => {
      live = false
    }
  }, [np.summary.mediaType, np.summary.id, np.videoId])

  useEffect(() => {
    const h = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [onClose])

  const choices = streams ? choicesFor(streams, np.streamId) : []

  const pick = async (c: Choice) => {
    if (c.current || busy) return onClose()
    setBusy(c.key)
    // A couple of seconds back, so nothing is missed around the switch.
    const at = Math.max(0, positionMs - 2_000)
    try {
      await api.play(c.stream.id, false, at)
      onClose()
    } catch (e) {
      // The source that was playing keeps going until the new one is ready, so a failed switch loses nothing.
      fail(e)
      setBusy(null)
    }
  }

  return (
    <div className="vo-pop" {...controlsProps} role="dialog" aria-label="Video quality">
      <h2><Icon.Quality aria-hidden="true" /> Quality</h2>
      {!streams && !error && <div className="center" style={{ padding: 16 }}><Spinner small /></div>}
      {error && <p className="muted">Couldn't load the other sources.</p>}
      {busy && <p className="muted" style={{ margin: '4px 10px 8px', fontSize: 12 }}>Starting… the current quality keeps playing until the new one is ready. Torrents can take up to a minute to find peers.</p>}
      {streams && choices.length === 0 && <p className="muted">No other sources for this title.</p>}
      {choices.map((c) => (
        <button key={c.key} className={`track-opt${c.current ? ' on' : ''}`} onClick={() => pick(c)} aria-pressed={c.current} disabled={!!busy && busy !== c.key}>
          <span className="radio" />
          <span className="grow" style={{ minWidth: 0 }}>
            <strong>{c.label}</strong>
            {c.detail && <span className="faint" style={{ display: 'block', fontSize: 12 }}>{c.detail}</span>}
          </span>
          {busy === c.key && <Spinner small />}
        </button>
      ))}
    </div>
  )
}
