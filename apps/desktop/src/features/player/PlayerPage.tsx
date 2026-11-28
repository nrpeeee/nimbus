import { useCallback, useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { api } from '../../services/api'
import { artUrl } from '../../services/artwork'
import { fmtTime, langName, pct, titleHref } from '../../services/format'
import type { PlayerSnapshot, Track } from '../../services/types'
import { usePlayer, useToast } from '../../app/state'
import { Art, Empty, Notice, Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { StatePill } from './NowPlayingBar'
import { UpNext } from './UpNext'
import { NetMeter } from './NetMeter'
import { useNextEpisode } from './useNextEpisode'
import { skip, togglePause } from './controls'
import { SubtitleDelay, VolumeControl } from './PlayerControls'
import { CastPicker } from './CastPicker'
import { castAvailable, useCast } from './cast'

export function SeekBar({ s }: { s: PlayerSnapshot }) {
  const ref = useRef<HTMLDivElement>(null)
  const [drag, setDrag] = useState<number | null>(null)
  const [hover, setHover] = useState<number | null>(null)
  const frac = (clientX: number) => {
    const r = ref.current!.getBoundingClientRect()
    return Math.min(1, Math.max(0, (clientX - r.left) / r.width))
  }
  const dur = s.durationMs
  const shown = drag ?? pct(s.positionMs, dur) / 100
  // How far ahead the player has already downloaded, drawn as a lighter band behind the progress.
  const buffered = dur > 0 ? Math.min(1, (s.positionMs + (s.bufferedMs ?? 0)) / dur) : 0
  return (
    <div
      ref={ref}
      className="seek"
      role="slider"
      aria-label="Seek"
      aria-valuemin={0}
      aria-valuemax={Math.round(dur / 1000)}
      aria-valuenow={Math.round(s.positionMs / 1000)}
      aria-valuetext={fmtTime(s.positionMs)}
      tabIndex={0}
      onKeyDown={(e) => {
        // Handled here only: the player's own arrow-key shortcuts (10 s, volume) must not also fire from this control.
        if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') skip(s, -5000)
        else if (e.key === 'ArrowRight' || e.key === 'ArrowUp') skip(s, 5000)
        else if (e.key === 'Home' && dur > 0) api.seek(0).catch(() => {})
        else if (e.key === 'End' && dur > 0) api.seek(Math.max(0, dur - 1000)).catch(() => {})
        else return
        e.preventDefault()
        e.stopPropagation()
      }}
      onPointerDown={(e) => {
        if (dur <= 0) return
        ;(e.target as HTMLElement).setPointerCapture(e.pointerId)
        setDrag(frac(e.clientX))
      }}
      onPointerMove={(e) => {
        if (dur <= 0) return
        const f = frac(e.clientX)
        setHover(f)
        if (drag != null) setDrag(f)
      }}
      onPointerUp={(e) => {
        if (drag == null) return
        const f = frac(e.clientX)
        setDrag(null)
        api.seek(f * dur).catch(() => {})
      }}
      onPointerCancel={() => setDrag(null)}
      onPointerLeave={() => setHover(null)}
    >
      <div className="seek-track">
        <div className="seek-buffer" style={{ width: `${buffered * 100}%` }} />
        <div className="seek-fill" style={{ width: `${shown * 100}%` }} />
      </div>
      <div className="seek-thumb" style={{ left: `${shown * 100}%` }} />
      {hover != null && <div className="seek-hover" style={{ left: `${hover * 100}%` }}>{fmtTime(hover * dur)}</div>}
    </div>
  )
}

export function trackName(t: Track) {
  const parts = [t.title, t.lang ? langName(t.lang) : null].filter(Boolean)
  const unique = [...new Set(parts)]
  return unique.length ? unique.join(' · ') : `Track ${t.id}`
}

export function PlayerPage() {
  const { view } = usePlayer()
  const toast = useToast()
  // Stable, because the cast menu searches for devices again whenever this changes.
  const fail = useCallback((e: unknown) => toast('error', (e as { message?: string })?.message ?? 'Player command failed'), [toast])
  const s = view?.snapshot
  const np = view?.nowPlaying
  const { hasNext, busy: nexting, goNext } = useNextEpisode(np)
  const [stats, setStats] = useState(false)
  const [castMenu, setCastMenu] = useState(false)
  const { active: casting } = useCast()

  // The snapshot changes several times a second while playing; the listener reads it from here rather than
  // being removed and added again at that rate.
  const latest = useRef({ s, np, fail })
  latest.current = { s, np, fail }
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const { s, np, fail } = latest.current
      if (!s || !np) return
      const target = e.target as HTMLElement | null
      if (target?.closest('input,select,textarea,[role=slider],[role="dialog"],.modal-scrim,.palette-scrim')) return
      if (e.key === ' ') {
        // Space on a focused button presses that button; pausing as well would undo it.
        if (target?.closest('button,a,[role="tab"]')) return
        e.preventDefault()
        togglePause(s).catch(fail)
      }
      if (e.key === 'ArrowLeft') skip(s, -10_000).catch(fail)
      if (e.key === 'ArrowRight') skip(s, 10_000).catch(fail)
      if (e.key.toLowerCase() === 'i') setStats((v) => !v)
    }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [])

  if (!view || !np || !s)
    return (
      <Empty title="Nothing is playing" action={<Link className="btn primary" to="/">Browse</Link>}>
        Pick something from your library or a catalog. Video opens in its own player window and you can control it from here.
      </Empty>
    )

  const audio = s.tracks.filter((t) => t.kind === 'audio')
  const subs = s.tracks.filter((t) => t.kind === 'subtitle')
  const subsOff = !subs.some((t) => t.selected)

  return (
    <div className="player-page">
      <div className="player-stage">
        {np.summary.poster && <div className="bg" style={{ backgroundImage: `url("${artUrl(np.summary.poster).replace(/["\\]/g, encodeURIComponent)}")` }} />}
        <div className="inner">
          <div className="poster-sm"><Art src={np.summary.poster} alt={np.summary.name} /></div>
          <div style={{ minWidth: 0 }}>
            <StatePill state={s.state} />
            <h1><Link to={titleHref(np.summary.mediaType, np.summary.id, np.summary.providerId)}>{np.summary.name}</Link></h1>
            <div className="meta-line" style={{ marginTop: 6 }}>
              {np.videoTitle && <span>{np.videoTitle}</span>}
              <span className="chip accent">{np.streamLabel}</span>
              <span>{np.providerName}</span>
              <NetMeter s={s} always={false} />
            </div>
            <div className="window-note"><Icon.Window /> Video plays in the player window. Space pauses, ← → skip 10s.</div>
          </div>
        </div>
      </div>

      {s.error && <Notice kind="error" title="Playback problem">{s.error}</Notice>}
      <UpNext view={view} />

      <div className="card transport">
        <SeekBar s={s} />
        <div className="times"><span>{fmtTime(s.positionMs)}</span><span>-{fmtTime(Math.max(0, s.durationMs - s.positionMs))}</span></div>
        <div className="transport-row">
          <VolumeControl volume={s.volume} muted={s.muted} showValue fail={fail} />
          <div className="transport-main">
            <button className="icon-btn" onClick={() => skip(s, -30_000).catch(fail)} aria-label="Back 30 seconds" title="Back 30s"><Icon.ChevronLeft /></button>
            <button className="icon-btn" onClick={() => skip(s, -10_000).catch(fail)} aria-label="Back 10 seconds"><Icon.Back10 /></button>
            <button className="icon-btn big" onClick={() => togglePause(s).catch(fail)} aria-label={s.state === 'paused' ? 'Play' : 'Pause'}>
              {s.state === 'paused' ? <Icon.Play /> : <Icon.Pause />}
            </button>
            {hasNext && (
              <button className="icon-btn" onClick={goNext} disabled={nexting} aria-label="Next episode" title="Next episode">
                {nexting ? <Spinner small /> : <Icon.SkipNext />}
              </button>
            )}
            <button className="icon-btn" onClick={() => skip(s, 10_000).catch(fail)} aria-label="Forward 10 seconds"><Icon.Fwd10 /></button>
            <button className="icon-btn" onClick={() => skip(s, 30_000).catch(fail)} aria-label="Forward 30 seconds" title="Forward 30s"><Icon.ChevronRight /></button>
          </div>
          <div className="transport-end">
            {stats && <div className="stats-pop"><NetMeter s={s} /></div>}
            {castMenu && <CastPicker np={np} positionMs={s.positionMs} onClose={() => setCastMenu(false)} fail={fail} controlsProps={{}} />}
            {castAvailable && (
              <button className={`icon-btn${castMenu || casting ? ' on' : ''}`} onClick={() => setCastMenu((c) => !c)} aria-label="Cast" aria-expanded={castMenu} title={casting ? `Casting to ${casting.device.friendlyName}` : 'Cast to a device'}><Icon.Cast /></button>
            )}
            <button className={`icon-btn${stats ? ' on' : ''}`} onClick={() => setStats((v) => !v)} aria-label="Stream stats" aria-pressed={stats} title="Stream stats (I)"><Icon.Info /></button>
            <button className="btn danger" onClick={() => api.stop().catch(fail)}><Icon.Stop /> Stop</button>
          </div>
        </div>
      </div>

      <div className="track-panels">
        <div className="card track-panel">
          <h2><Icon.Audio aria-hidden="true" /> Audio</h2>
          {audio.length === 0 && <p className="muted">No audio tracks reported yet.</p>}
          {audio.map((t) => (
            <button key={t.id} className={`track-opt${t.selected ? ' on' : ''}`} onClick={() => api.selectAudio(t.id).catch(fail)} aria-pressed={t.selected}>
              <span className="radio" />
              {trackName(t)}
              {t.codec && <span className="chip tag">{t.codec.toUpperCase()}</span>}
            </button>
          ))}
        </div>
        <div className="card track-panel">
          <h2><Icon.Captions aria-hidden="true" /> Subtitles</h2>
          <button className={`track-opt${subsOff ? ' on' : ''}`} onClick={() => api.selectSubtitle(null).catch(fail)} aria-pressed={subsOff}>
            <span className="radio" /> Off
          </button>
          {subs.map((t) => (
            <button key={t.id} className={`track-opt${t.selected ? ' on' : ''}`} onClick={() => api.selectSubtitle(t.id).catch(fail)} aria-pressed={t.selected}>
              <span className="radio" />
              {trackName(t)}
              {t.external && <span className="chip tag">Add-on</span>}
            </button>
          ))}
          <SubtitleDelay delayMs={s.subtitleDelayMs} reset fail={fail} />
        </div>
      </div>
    </div>
  )
}
