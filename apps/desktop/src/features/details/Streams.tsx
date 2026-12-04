import { useState } from 'react'
import { Link } from 'react-router-dom'
import { AlertTriangle, Captions, ChevronDown, Clock, Copy, Info, Play, ShieldX } from 'lucide-react'
import { fmtSize, fmtTime, langName, resolutionLabel } from '../../services/format'
import type { AppError, PlaybackProgress, RankedStream, StreamsView } from '../../services/types'
import { ErrorNotice, Spinner } from '../../components/ui'
import { SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON } from '../../components/glass'

const SOURCE_KIND: Record<string, string> = { web: 'WEB', bluRay: 'BluRay', remux: 'Remux', cam: 'CAM' }
const KIND_LABEL: Record<string, string> = { url: 'HTTP', torrent: 'Torrent', youTube: 'YouTube', external: 'External' }

const TAG = 'inline-flex items-center gap-1 rounded-md border border-white/10 bg-white/[0.05] px-1.5 py-0.5 text-[11px] font-medium text-mist'
const TAG_WARN = 'inline-flex items-center gap-1 rounded-md border border-warn/30 bg-warn/10 px-1.5 py-0.5 text-[11px] font-medium text-warn'
const TAG_DANGER = 'inline-flex items-center gap-1 rounded-md border border-danger/30 bg-danger/10 px-1.5 py-0.5 text-[11px] font-medium text-danger'
const TAG_ACCENT = 'inline-flex items-center gap-1 rounded-md border border-celeste/40 bg-celeste/15 px-1.5 py-0.5 text-[11px] font-medium text-celeste-soft'

/** The best stream's resolution, for the Play button ("Play Now · 4K"). */
export const streamQuality = (r: RankedStream | undefined) => (r ? resolutionLabel(r.quality.resolution) : null)

/** One source, as the design's stream row: what it is, where it comes from, its quality, and a play button. */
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
      {r.stream.source.kind === 'torrent' && (
        <span className={TAG_WARN} title="Downloaded peer to peer; other peers can see your IP address">Torrent</span>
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
      <p className="truncate text-sm font-semibold text-pearl" title={lines.join(' · ') || undefined}>{label}</p>
      <p className="mt-0.5 truncate text-xs text-muted">{mono}</p>
      <div className="mt-2 flex flex-wrap gap-1.5">{tags}</div>
      {r.unsupportedReason && (
        <p className="mt-2 flex items-center gap-1.5 text-xs text-warn">
          {r.unsupportedReason.startsWith('Blocked') ? <ShieldX className="h-3.5 w-3.5" aria-hidden="true" /> : <Info className="h-3.5 w-3.5" aria-hidden="true" />}
          {r.unsupportedReason}
        </p>
      )}
    </div>
  )
  const side = (res || size) && (
    <span className="hidden text-xs font-semibold tabular-nums text-celeste sm:inline">{[res, size].filter(Boolean).join(' · ')}</span>
  )

  if (!r.playable) {
    return (
      <div className="flex w-full items-start gap-4 rounded-xl p-3.5 opacity-70 nimbus-glass">
        {body}
        {r.stream.source.kind === 'external' && (
          <button
            type="button"
            className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl nimbus-focus"
            onClick={() => {
              if (r.stream.source.kind === 'external') navigator.clipboard?.writeText(r.stream.source.url).catch(() => {})
            }}
          >
            <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy link
          </button>
        )}
      </div>
    )
  }
  return (
    <div className="rounded-xl transition-colors nimbus-glass hover:border-celeste/50 hover:bg-white/[0.08]">
      <button
        type="button"
        onClick={onPlay}
        aria-label={`Play ${res ?? ''} ${label} from ${r.stream.providerName}`.replace(/\s+/g, ' ')}
        className="flex w-full cursor-pointer items-center gap-4 rounded-xl p-3.5 text-left nimbus-focus"
      >
        {body}
        <span className="flex shrink-0 items-center gap-3">
          {side}
          <span className="inline-flex h-8 w-8 items-center justify-center rounded-lg bg-pearl text-canvas">
            {busy ? <Spinner small /> : <Play className="ml-0.5 h-3.5 w-3.5 fill-canvas" aria-hidden="true" />}
          </span>
        </span>
      </button>
      {r.reasons.length > 0 && (
        <details className="group/why px-3.5 pb-3 text-xs text-muted">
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
        <h3 className="font-display text-base font-semibold text-pearl">
          {heading}
          {data && ` (${playable.length})`}
        </h3>
        <Link to="/addons" className="rounded text-xs font-medium text-celeste hover:underline nimbus-focus">
          Manage Extensions
        </Link>
      </div>

      {canResume && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl px-4 py-3 text-sm text-mist nimbus-glass">
          <span>
            {fromStart ? 'Starting from the beginning' : <>Resuming from <strong className="tabular-nums text-pearl">{fmtTime(progress!.positionMs)}</strong></>}
          </span>
          <div role="group" aria-label="Where to start" className={SEGMENTS}>
            <button type="button" aria-pressed={!fromStart} className={`${SEGMENT} ${!fromStart ? SEGMENT_ON : SEGMENT_IDLE}`} onClick={() => setFromStart(false)}>
              Resume
            </button>
            <button type="button" aria-pressed={fromStart} className={`${SEGMENT} ${fromStart ? SEGMENT_ON : SEGMENT_IDLE}`} onClick={() => setFromStart(true)}>
              Start over
            </button>
          </div>
        </div>
      )}

      {loading && (
        <div className="flex items-center gap-3 rounded-xl p-5 text-sm text-muted nimbus-glass">
          <Spinner small /> Asking your extensions… slow ones can take up to 40 seconds.
        </div>
      )}
      {error && <ErrorNotice error={error} onRetry={onRetry} />}
      {data?.failures.map((f) => (
        <div key={f.providerId} className="flex items-start gap-3 rounded-xl border border-warn/25 bg-warn/[0.08] p-3.5 text-sm text-mist">
          <AlertTriangle className="mt-0.5 h-4 w-4 flex-none text-warn" aria-hidden="true" />
          <span>
            <strong className="text-pearl">{f.providerName}: </strong>
            {f.message}
          </span>
        </div>
      ))}
      {data && data.streams.length === 0 && (
        <div className="rounded-xl p-5 text-sm text-muted nimbus-glass">
          None of your extensions returned a stream for this. Extensions that only provide catalogs (like Cinemeta) don't supply streams.
        </div>
      )}
      {playable.length > 0 && (
        <div className="space-y-2.5">
          {playable.map((r, i) => (
            <StreamRow key={r.id} r={r} best={i === 0} busy={busy === r.id} onPlay={() => onPlay(r.id)} />
          ))}
        </div>
      )}
      {other.length > 0 && (
        <>
          <button
            type="button"
            onClick={() => setShowOther((v) => !v)}
            aria-expanded={showOther}
            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-1 py-1 text-xs font-medium text-muted hover:text-pearl nimbus-focus"
          >
            <ChevronDown className={`h-3.5 w-3.5 transition-transform ${showOther ? '' : '-rotate-90'}`} aria-hidden="true" />
            Can't play here ({other.length})
          </button>
          {showOther && (
            <div className="space-y-2.5">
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
