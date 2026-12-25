// The player's quality menu: the other sources of the title that is playing, one per resolution (480p up to 4K),
// so the picture quality can be changed without leaving the player. Picking one restarts at the same position.
import { useEffect, useMemo, useState, type HTMLAttributes } from 'react'
import { api } from '../../services/api'
import { fmtSize, resolutionLabel } from '../../services/format'
import type { NowPlayingInfo, RankedStream } from '../../services/types'
import { useBusyToast } from '../../app/state'
import { Spinner } from '../../components/ui'
import { Panel, Option } from './parts'

const ORDER = ['2160p', '1080p', '720p', '480p'] as const

interface Choice {
  key: string
  label: string
  detail: string
  stream: RankedStream
  current: boolean
}

function detail(r: RankedStream): string {
  return [
    r.stream.providerName,
    r.quality.cacheStatus === 'cached' ? 'Instant' : null,
    r.stream.source.kind === 'torrent' && r.quality.seeders != null ? `${r.quality.seeders} seeders` : null,
    fmtSize(r.quality.sizeBytes),
    r.quality.dolbyVision ? 'Dolby Vision' : r.quality.hdr ? 'HDR' : null,
  ]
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

export function QualityPicker({ np, positionMs, onClose, fail, controlsProps, className }: {
  np: NowPlayingInfo
  positionMs: number
  onClose: () => void
  fail: (e: unknown) => void
  controlsProps: HTMLAttributes<HTMLElement>
  className?: string
}) {
  const [streams, setStreams] = useState<RankedStream[] | null>(null)
  const [error, setError] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  useBusyToast(!!busy, 'Starting… the current quality keeps playing until the new one is ready. Torrents can take up to a minute to find peers.')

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

  const choices = useMemo(() => (streams ? choicesFor(streams, np.streamId) : []), [streams, np.streamId])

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
    <Panel title="Quality & sources" label="Video quality" onClose={onClose} className={className} {...controlsProps}>
      <p className="text-[11px] leading-relaxed text-muted">The best source for each resolution. Switching carries on from the same spot.</p>
      {!streams && !error && (
        <div className="flex justify-center p-4">
          <Spinner small />
        </div>
      )}
      {error && <p className="text-xs text-muted">Couldn't load the other sources</p>}
      {streams && choices.length === 0 && <p className="text-xs text-muted">No other sources for this title</p>}
      <div className="space-y-1.5">
        {choices.map((c) => (
          <Option key={c.key} on={c.current} onClick={() => pick(c)} disabled={!!busy && busy !== c.key} aside={busy === c.key ? <Spinner small /> : undefined}>
            <span className="block text-xs font-medium text-pearl">{c.label}</span>
            {c.detail && <span className="block truncate text-[11px] text-muted">{c.detail}</span>}
          </Option>
        ))}
      </div>
    </Panel>
  )
}
