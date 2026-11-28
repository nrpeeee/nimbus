import { useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api } from '../../services/api'
import { fmtSize, fmtTime, langName, resolutionLabel } from '../../services/format'
import type { PlayableRef, PlaybackProgress, RankedStream } from '../../services/types'
import { useAsync, usePlayerActions } from '../../app/state'
import { ErrorNotice, Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { useFocusTrap } from '../../components/a11y'

const SOURCE_KIND: Record<string, string> = { web: 'WEB', bluRay: 'BluRay', remux: 'Remux', cam: 'CAM' }

function SourceCard({ r, best, busy, onPlay }: { r: RankedStream; best: boolean; busy: boolean; onPlay: () => void }) {
  const q = r.quality
  const lines = (r.stream.description ?? r.stream.filename ?? '').split('\n').filter(Boolean)
  const size = fmtSize(q.sizeBytes)
  const subs = r.stream.subtitles.length
  const res = resolutionLabel(q.resolution) ?? (r.stream.source.kind === 'url' ? 'HTTP' : r.stream.source.kind === 'torrent' ? 'P2P' : '—')
  const activate = () => r.playable && !busy && onPlay()
  return (
    <div
      className={`source${r.playable ? ' playable' : ' disabled'}${best ? ' best' : ''}`}
      role={r.playable ? 'button' : undefined}
      tabIndex={r.playable ? 0 : undefined}
      onClick={activate}
      onKeyDown={(e) => (e.key === 'Enter' || e.key === ' ') && (e.preventDefault(), activate())}
      aria-label={r.playable ? `Play ${res} from ${r.stream.providerName}` : undefined}
    >
      <div className="source-res">{res}</div>
      <div className="source-main">
        <div className="source-provider">
          {r.stream.providerName}
          {best && <span className="chip accent">Best match</span>}
        </div>
        <div className="source-desc" title={lines.join(' · ')}>{lines[0] ?? r.stream.name?.replace('\n', ' ') ?? 'Source'}</div>
        <div className="source-chips">
          {r.stream.source.kind === 'torrent' && <span className="chip warn" title="Downloaded peer to peer; other peers can see your IP address">Torrent</span>}
          {q.dolbyVision && <span className="chip violet">Dolby Vision</span>}
          {q.hdr && !q.dolbyVision && <span className="chip violet">HDR</span>}
          {q.source && <span className={`chip${q.source === 'cam' ? ' danger' : ''}`}>{SOURCE_KIND[q.source]}</span>}
          {q.codec && <span className="chip">{q.codec}</span>}
          {q.audio && <span className="chip">{q.audio}</span>}
          {size && <span className="chip">{size}</span>}
          {q.languages.map((l) => <span key={l} className="chip">{langName(l)}</span>)}
          {q.multiAudio && <span className="chip">Multi-audio</span>}
          {subs > 0 && <span className="chip"><Icon.Captions />{subs}</span>}
          {r.stream.expires && <span className="chip"><Icon.Clock />Expiring link</span>}
        </div>
        {r.unsupportedReason && (
          <div className="why" style={{ color: 'var(--warn)', display: 'flex', gap: 6, alignItems: 'center' }}>
            {r.unsupportedReason.startsWith('Blocked') ? <Icon.ShieldX width={14} /> : <Icon.Info width={14} />} {r.unsupportedReason}
          </div>
        )}
        {r.playable && r.reasons.length > 0 && (
          <details className="why" onClick={(e) => e.stopPropagation()}>
            <summary><Icon.Info width={13} /> Why this order</summary>
            <ul>{r.reasons.map((x) => <li key={x}>{x}</li>)}</ul>
          </details>
        )}
      </div>
      {r.playable ? (
        <button className="icon-btn round" tabIndex={-1} aria-hidden="true">{busy ? <Spinner small /> : <Icon.Play />}</button>
      ) : r.stream.source.kind === 'external' ? (
        <button
          className="btn sm"
          onClick={(e) => {
            e.stopPropagation()
            if (r.stream.source.kind === 'external') navigator.clipboard?.writeText(r.stream.source.url).catch(() => {})
          }}
        >
          Copy link
        </button>
      ) : (
        <span />
      )}
    </div>
  )
}

export function SourcesDrawer({ target, title, subtitle, progress, onClose }: {
  target: PlayableRef
  title: string
  subtitle?: string | null
  progress?: PlaybackProgress | null
  onClose: () => void
}) {
  const data = useAsync(() => api.streams(target), [target.mediaType, target.id, target.videoId])
  const player = usePlayerActions()
  const nav = useNavigate()
  const canResume = !!progress && !progress.completed && progress.positionMs > 30_000
  const [fromStart, setFromStart] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  const [showOther, setShowOther] = useState(false)
  const drawer = useRef<HTMLElement>(null)
  useFocusTrap(drawer)

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      e.stopPropagation()
      onClose()
    }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [onClose])

  const play = async (id: string) => {
    // One at a time: a second click while a source is still starting would only queue behind it.
    if (busy !== null) return
    setBusy(id)
    const ok = await player.play(id, fromStart)
    setBusy(null)
    if (ok) nav('/player')
  }

  const playable = data.data?.streams.filter((s) => s.playable) ?? []
  const other = data.data?.streams.filter((s) => !s.playable) ?? []

  return (
    <>
      <div className="drawer-scrim" onClick={onClose} aria-hidden="true" />
      <aside ref={drawer} className="drawer" role="dialog" aria-modal="true" aria-label={`Sources for ${title}`}>
        <div className="drawer-head">
          <div className="grow">
            <div className="faint" style={{ fontSize: 12, fontWeight: 650, letterSpacing: '.06em', textTransform: 'uppercase' }}>Sources</div>
            <h2>{title}</h2>
            {subtitle && <div className="muted" style={{ fontSize: 13 }}>{subtitle}</div>}
          </div>
          <button className="icon-btn" onClick={onClose} aria-label="Close"><Icon.X /></button>
        </div>
        <div className="drawer-body">
          {canResume && (
            <div className="resume-choice">
              <div className="grow">
                {fromStart ? 'Starting from the beginning' : <>Resuming from <strong>{fmtTime(progress!.positionMs)}</strong></>}
              </div>
              <div className="seg">
                <button className={!fromStart ? 'active' : ''} aria-pressed={!fromStart} onClick={() => setFromStart(false)}>Resume</button>
                <button className={fromStart ? 'active' : ''} aria-pressed={fromStart} onClick={() => setFromStart(true)}>Start over</button>
              </div>
            </div>
          )}
          {data.loading && <div className="center"><Spinner /><div className="muted" style={{ marginTop: 12 }}>Asking your add-ons…</div></div>}
          {data.error && <ErrorNotice error={data.error} onRetry={data.reload} />}
          {data.data?.failures.map((f) => (
            <div key={f.providerId} className="notice warn"><Icon.Alert /><div className="grow"><strong>{f.providerName}</strong>{f.message}</div></div>
          ))}
          {data.data && data.data.streams.length === 0 && (
            <div className="empty" style={{ padding: '40px 10px' }}>
              <h3>No sources found</h3>
              <p>None of your add-ons returned a source for this. Add-ons that only provide catalogs (like Cinemeta) don't supply streams.</p>
            </div>
          )}
          {playable.map((r, i) => <SourceCard key={r.id} r={r} best={i === 0} busy={busy === r.id} onPlay={() => play(r.id)} />)}
          {other.length > 0 && (
            <>
              <div className="group-label">
                <button onClick={() => setShowOther((v) => !v)} aria-expanded={showOther}>
                  <Icon.ChevronDown style={{ transform: showOther ? 'none' : 'rotate(-90deg)', transition: 'transform .15s' }} />
                  Can't play here ({other.length})
                </button>
              </div>
              {showOther && other.map((r) => <SourceCard key={r.id} r={r} best={false} busy={false} onPlay={() => {}} />)}
            </>
          )}
        </div>
      </aside>
    </>
  )
}
