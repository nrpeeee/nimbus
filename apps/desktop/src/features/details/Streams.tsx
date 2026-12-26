import { useState } from 'react'
import { Link } from 'react-router-dom'
import { AlertTriangle, Captions, ChevronDown, Clock, Copy, Info, Play, ShieldX } from 'lucide-react'
import { fmtSize, fmtTime, langName, resolutionLabel } from '../../services/format'
import type { AppError, PlaybackProgress, RankedStream, StreamsView } from '../../services/types'
import { ErrorNotice, Spinner } from '../../components/ui'
import { SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON, TAG, TAG_ACCENT, TAG_DANGER, TAG_OK, TAG_WARN } from '../../components/glass'

const SOURCE_KIND: Record<string, string> = { web: 'WEB', bluRay: 'BluRay', remux: 'Remux', cam: 'CAM' }
const KIND_LABEL: Record<string, string> = { url: 'HTTP', torrent: 'Torrent', youTube: 'YouTube', external: 'External' }

/** The best stream's resolution, for the Play button ("Play Now · 4K"). */
export const streamQuality = (r: RankedStream | undefined) => (r ? resolutionLabel(r.quality.resolution) : null)

/** One source as a table-like row: resolution, what it is and where it comes from, size, and a play button. */
function StreamRow({ r, best, busy, onPlay }: { r: RankedStream; best: boolean; busy: boolean; onPlay: () => void }) {
  const q = r.quality
  const lines = (r.stream.description ?? r.stream.filename ?? '').split('\n').filter(Boolean)
  const size = fmtSize(q.sizeBytes)
  const subs = r.stream.subtitles.length
  const res = resolutionLabel(q.resolution)
  const label = lines[0] ?? r.stream.name?.replace('\n', ' ') ?? 'Source'
  const mono = [r.stream.providerName, KIND_LABEL[r.stream.source.kind], q.codec].filter(Boolean).join(' · ')
  const tags = (
    <>
      {best && <span className={TAG_ACCENT}>Best match</span>}
      {q.cacheStatus === 'cached' && (
        <span className={TAG_OK} title="Cached by the provider for instant HTTP playback">Instant</span>
      )}
      {q.cacheStatus === 'uncached' && (
        <span className={TAG_WARN} title="Not cached yet; opening triggers a remote download first">Uncached</span>
      )}
      {r.stream.source.kind === 'torrent' && (
        <span className={TAG_WARN} title="Downloaded peer to peer; other peers can see your IP address">Torrent</span>
      )}
      {q.seeders != null && (r.stream.source.kind === 'torrent' || q.cacheStatus !== 'cached') && (
        <span
          className={
            r.stream.source.kind === 'torrent' && q.seeders === 0
              ? TAG_DANGER
              : r.stream.source.kind === 'torrent' && q.seeders < 5
                ? TAG_WARN
                : TAG
          }
          title="Reported seeders"
        >
          {q.seeders} {q.seeders === 1 ? 'seeder' : 'seeders'}
        </span>
      )}
      {q.dolbyVision && <span className={TAG}>Dolby Vision</span>}
      {q.hdr && !q.dolbyVision && <span className={TAG}>HDR</span>}
      {q.source && <span className={q.source === 'cam' ? TAG_DANGER : TAG}>{SOURCE_KIND[q.source]}</span>}
      {q.audio && <span className={TAG}>{q.audio}</span>}
      {q.languages.map((l) => (
        <span key={l} className={TAG}>{langName(l)}</span>
      ))}
      {q.multiAudio && <span className={TAG}>Multi-audio</span>}
      {subs > 0 && (
        <span className={TAG}>
          <Captions className="h-3 w-3" aria-hidden="true" />
          {subs}
        </span>
      )}
      {r.stream.expires && (
        <span className={TAG}>
          <Clock className="h-3 w-3" aria-hidden="true" />
          Expiring link
        </span>
      )}
    </>
  )
  const body = (
    <div className="min-w-0 flex-1">
      <p className="truncate text-[13px] font-medium text-pearl" title={lines.join(' · ') || undefined}>{label}</p>
      <div className="mt-1 flex flex-wrap items-center gap-1">
        <span className="mr-1 truncate text-xs text-muted">{mono}</span>
        {tags}
      </div>
      {r.unsupportedReason && (
        <p className="mt-2 flex items-center gap-1.5 text-xs text-warn">
          {r.unsupportedReason.startsWith('Blocked') ? <ShieldX className="h-4 w-4" aria-hidden="true" /> : <Info className="h-4 w-4" aria-hidden="true" />}
          {r.unsupportedReason}
        </p>
      )}
    </div>
  )
  // Fixed widths, so resolutions and sizes line up down the list.
  const resolution = <span className="w-12 shrink-0 text-[13px] font-medium tabular-nums text-pearl">{res ?? '–'}</span>
  const weight = <span className="w-16 shrink-0 text-right text-xs tabular-nums text-mist">{size}</span>

  if (!r.playable) {
    return (
      <div className="flex w-full items-center gap-3 px-3 py-2 opacity-70">
        {resolution}
        {body}
        {weight}
        {r.stream.source.kind === 'external' && (
          <button
            type="button"
            data-nav
            className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl nimbus-focus"
            onClick={() => {
              if (r.stream.source.kind === 'external') navigator.clipboard?.writeText(r.stream.source.url).catch(() => {})
            }}
          >
            <Copy className="h-4 w-4" aria-hidden="true" /> Copy link
          </button>
        )}
      </div>
    )
  }
  return (
    <div className="transition-colors hover:bg-white/[0.04]">
      <button
        type="button"
        data-nav
        onClick={onPlay}
        aria-label={`Play ${res ?? ''} ${label} from ${r.stream.providerName}`.replace(/\s+/g, ' ')}
        className="flex w-full cursor-pointer items-center gap-3 rounded-lg px-3 py-2 text-left nimbus-focus focus-visible:outline-offset-[-2px]!"
      >
        {resolution}
        {body}
        {weight}
        <span className={`inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md ${best ? 'bg-pearl text-canvas' : 'bg-white/[0.08] text-pearl'}`}>
          {busy ? <Spinner small /> : <Play className="ml-0.5 h-3.5 w-3.5 fill-current" aria-hidden="true" />}
        </span>
      </button>
      {r.reasons.length > 0 && (
        <details className="group/why pb-2 pl-[72px] pr-3 text-xs text-muted">
          <summary className="inline-flex cursor-pointer list-none items-center gap-1 rounded hover:text-pearl nimbus-focus">
            <Info className="h-3 w-3" aria-hidden="true" /> Why this order
          </summary>
          <ul className="mt-1.5 list-disc space-y-0.5 pl-5">
            {r.reasons.map((x) => (
              <li key={x}>{x}</li>
            ))}
          </ul>
        </details>
      )}
    </div>
  )
}

/**
 * The design's "streams" list inside the title dialog: every source the add-ons returned for the movie or the chosen
 * episode, best first, with the ones that can't play here folded away. Resume or start over applies to all of them.
 */
export function StreamList({
  data,
  loading,
  error,
  onRetry,
  progress,
  fromStart,
  setFromStart,
  busy,
  onPlay,
  heading,
}: {
  data: StreamsView | null
  loading: boolean
  error: AppError | null
  onRetry: () => void
  progress?: PlaybackProgress | null
  fromStart: boolean
  setFromStart: (v: boolean) => void
  busy: string | null
  onPlay: (id: string) => void
  heading: string
}) {
  const [showOther, setShowOther] = useState(false)
  const playable = data?.streams.filter((s) => s.playable) ?? []
  const other = data?.streams.filter((s) => !s.playable) ?? []
  const canResume = !!progress && !progress.completed && progress.positionMs > 30_000

  return (
    <section id="title-streams" aria-label="Streams" className="scroll-mt-6 space-y-3">
      <div className="flex items-center justify-between gap-3">
        <h3 className="text-sm font-medium text-pearl">
          {heading}
          {data && <span className="ml-1 text-xs font-normal tabular-nums text-muted"> {playable.length}</span>}
        </h3>
        <Link to="/addons" data-nav className="rounded text-xs font-medium text-muted hover:text-pearl hover:underline nimbus-focus">
          Manage extensions
        </Link>
      </div>

      {canResume && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg px-3 py-2 text-[13px] text-mist nimbus-glass">
          <span>
            {fromStart ? 'Starting from the beginning' : <>Resuming from <strong className="tabular-nums text-pearl">{fmtTime(progress!.positionMs)}</strong></>}
          </span>
          <div role="group" aria-label="Where to start" className={SEGMENTS}>
            <button type="button" data-nav aria-pressed={!fromStart} className={`${SEGMENT} ${!fromStart ? SEGMENT_ON : SEGMENT_IDLE}`} onClick={() => setFromStart(false)}>
              Resume
            </button>
            <button type="button" data-nav aria-pressed={fromStart} className={`${SEGMENT} ${fromStart ? SEGMENT_ON : SEGMENT_IDLE}`} onClick={() => setFromStart(true)}>
              Start over
            </button>
          </div>
        </div>
      )}

      {loading && (
        <div className="flex items-center gap-3 rounded-lg p-4 text-[13px] text-muted nimbus-glass">
          <Spinner small /> Asking your extensions… slow ones can take up to 40 seconds.
        </div>
      )}
      {error && <ErrorNotice error={error} onRetry={onRetry} />}
      {data?.failures.map((f) => (
        <div key={f.providerId} className="flex items-start gap-3 rounded-lg border border-warn/25 bg-warn/[0.08] p-3 text-sm text-mist">
          <AlertTriangle className="mt-0.5 h-4 w-4 flex-none text-warn" aria-hidden="true" />
          <span>
            <strong className="text-pearl">{f.providerName}: </strong>
            {f.message}
          </span>
        </div>
      ))}
      {data && data.streams.length === 0 && (
        <div className="rounded-lg p-4 text-[13px] text-muted nimbus-glass">
          None of your extensions returned a stream for this. Extensions that only provide catalogs (like Cinemeta) don't supply streams.
        </div>
      )}
      {playable.length > 0 && (
        <div className="divide-y divide-white/[0.06] rounded-lg nimbus-glass">
          {playable.map((r, i) => (
            <StreamRow key={r.id} r={r} best={i === 0} busy={busy === r.id} onPlay={() => onPlay(r.id)} />
          ))}
        </div>
      )}
      {other.length > 0 && (
        <>
          <button
            type="button"
            data-nav
            onClick={() => setShowOther((v) => !v)}
            aria-expanded={showOther}
            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-1 py-1 text-xs font-medium text-muted hover:text-pearl nimbus-focus"
          >
            <ChevronDown className={`h-3.5 w-3.5 transition-transform ${showOther ? '' : '-rotate-90'}`} aria-hidden="true" />
            Can't play here ({other.length})
          </button>
          {showOther && (
            <div className="divide-y divide-white/[0.06] rounded-lg nimbus-glass">
              {other.map((r) => (
                <StreamRow key={r.id} r={r} best={false} busy={false} onPlay={() => {}} />
              ))}
            </div>
          )}
        </>
      )}
    </section>
  )
}
