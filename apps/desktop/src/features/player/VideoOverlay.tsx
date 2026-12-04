// Full-window player UI drawn over embedded video (Windows). The page itself
// is transparent here, so mpv's video shows through everywhere except the
// controls. Controls hide after a few idle seconds while playing.
import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, inTauri } from '../../services/api'
import { fmtTime, titleHref } from '../../services/format'
import { usePlayer, useToast } from '../../app/state'
import { Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { SeekBar, trackName } from './PlayerPage'
import { UpNext } from './UpNext'
import { NetMeter } from './NetMeter'
import { QualityPicker } from './QualityPicker'
import { CastPicker } from './CastPicker'
import { castAvailable, stopCasting, useCast } from './cast'
import { SubtitleDelay, VolumeControl } from './PlayerControls'
import { StatsPanel } from './StatsPanel'
import { EpisodeDrawer } from './EpisodeDrawer'
import { PausedInfo } from './PausedInfo'
import { useNextEpisode } from './useNextEpisode'
import { skip, stateLabel, togglePause } from './controls'
import { fileToBase64, packVobSub, planSubtitleFiles } from './subtitleFiles'

const IDLE_MS = 2800

export function VideoOverlay() {
  const { view } = usePlayer()
  const nav = useNavigate()
  const toast = useToast()
  const fail = useCallback((e: unknown) => toast('error', (e as { message?: string })?.message ?? 'Player command failed'), [toast])
  const [idle, setIdle] = useState(false)
  const [panel, setPanel] = useState(false)
  const [quality, setQuality] = useState(false)
  const [castMenu, setCastMenu] = useState(false)
  const casting = useCast().active
  const [stats, setStats] = useState(false)
  const fileInput = useRef<HTMLInputElement>(null)
  const [fullscreen, setFullscreen] = useState(false)
  const [drawer, setDrawer] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  const overControls = useRef(false)
  const clickTimer = useRef<number | undefined>(undefined)
  const panelBtn = useRef<HTMLButtonElement>(null)
  const wasPanel = useRef(false)

  const s = view?.snapshot
  const np = view?.nowPlaying
  const backHref = useRef<string | null>(null)
  if (np && !backHref.current) backHref.current = titleHref(np.summary.mediaType, np.summary.id, np.summary.providerId)
  const { hasNext, busy: nexting, goNext } = useNextEpisode(np)

  // Show controls, then hide them again after a pause in mouse movement.
  const wake = useCallback(() => {
    setIdle(false)
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => {
      if (!overControls.current) setIdle(true)
    }, IDLE_MS)
  }, [])
  useEffect(() => {
    wake()
    return () => window.clearTimeout(timer.current)
  }, [wake])

  // Opening the track picker moves focus into it; closing it hands focus back to its button.
  useEffect(() => {
    if (panel) document.querySelector<HTMLElement>('.vo-pop button')?.focus()
    else if (wasPanel.current) panelBtn.current?.focus()
    wasPanel.current = panel
  }, [panel])

  const playing = s?.state === 'playing'
  const hidden = idle && playing && !panel && !quality && !castMenu && !drawer
  // The paused overlay steps aside whenever a panel or the right-hand drawer is open, so they never overlap.
  const pausedIdle = s?.state === 'paused' && !panel && !quality && !castMenu && !drawer

  const leave = useCallback(async () => {
    if (fullscreen) await api.fullscreen(false).catch(() => {})
    // Leaving the player ends a cast too, or the TV would carry on with nothing to control it.
    await stopCasting(false)
    await api.stop().catch(() => {})
    nav(backHref.current ?? '/', { replace: true })
  }, [fullscreen, nav])

  // Back to the title while playback carries on in the mini player at the bottom of the app.
  const miniPlayer = useCallback(async () => {
    if (fullscreen) await api.fullscreen(false).catch(() => {})
    nav(backHref.current ?? '/')
  }, [fullscreen, nav])

  const toggleFullscreen = useCallback(() => {
    api.fullscreen().then(setFullscreen).catch(fail)
  }, [fail])

  // Same as the player page: keep one listener and read the newest values from a ref.
  // A pending single-click pause must not fire after the player is gone.
  useEffect(() => () => window.clearTimeout(clickTimer.current), [])

  const keyState = useRef({ s, panel, quality, castMenu, drawer, fullscreen, hasNext, goNext, wake, fail, toggleFullscreen, leave })
  keyState.current = { s, panel, quality, castMenu, drawer, fullscreen, hasNext, goNext, wake, fail, toggleFullscreen, leave }
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const { s, panel, quality, castMenu, drawer, fullscreen, hasNext, goNext, wake, fail, toggleFullscreen, leave } = keyState.current
      if (!s) return
      const target = e.target as HTMLElement | null
      if (target?.closest('input,select,textarea,.select')) return
      wake()
      // Space on a focused button presses that button instead of pausing the video.
      if ((e.key === ' ' || e.key === 'k') && target?.closest('button,a,[role="slider"],[role="tab"]')) return
      switch (e.key) {
        case ' ':
        case 'k':
          e.preventDefault()
          togglePause(s).catch(fail)
          break
        case 'ArrowLeft':
          e.preventDefault()
          skip(s, -10_000).catch(fail)
          break
        case 'ArrowRight':
          e.preventDefault()
          skip(s, 10_000).catch(fail)
          break
        case 'ArrowUp':
          e.preventDefault()
          api.setVolume(Math.min(130, s.volume + 5)).catch(fail)
          break
        case 'ArrowDown':
          e.preventDefault()
          api.setVolume(Math.max(0, s.volume - 5)).catch(fail)
          break
        case 'm':
          api.setMuted(!s.muted).catch(fail)
          break
        case 'i':
          setStats((v) => !v)
          break
        case 'N': // Shift+N
          if (hasNext) {
            e.preventDefault()
            goNext()
          }
          break
        case 'f':
          toggleFullscreen()
          break
        case 'Escape':
          if (drawer) setDrawer(false)
          else if (panel) setPanel(false)
          else if (quality) setQuality(false)
          else if (castMenu) setCastMenu(false)
          else if (fullscreen) api.fullscreen(false).then(setFullscreen).catch(fail)
          else leave()
          break
      }
    }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [])

  if (!s || !np) return <div className="vo" />

  const audio = s.tracks.filter((t) => t.kind === 'audio')
  const subs = s.tracks.filter((t) => t.kind === 'subtitle')
  const subsOff = !subs.some((t) => t.selected)
  const busy = s.state === 'buffering' || s.state === 'resolving' || (s.state === 'playing' && s.durationMs === 0)

  // Single click toggles pause; double click toggles fullscreen.
  const onSurfaceClick = () => {
    // A click on the picture while something is open closes that, rather than pausing the video.
    if (panel || quality || castMenu || drawer) {
      setDrawer(false)
      setPanel(false)
      setQuality(false)
      setCastMenu(false)
      return
    }
    window.clearTimeout(clickTimer.current)
    clickTimer.current = window.setTimeout(() => togglePause(s).catch(fail), 220)
  }
  const onSurfaceDouble = () => {
    window.clearTimeout(clickTimer.current)
    toggleFullscreen()
  }
  // A subtitle file from disk: read it here (the player can't be handed a path from the page) and send it over.
  const pickSubtitleFile = async (file: File | undefined) => {
    if (!file) return
    try {
      await api.addSubtitleFile(file.name, await fileToBase64(file))
      toast('ok', `Loaded ${file.name}`)
    } catch (e) {
      fail(e)
    }
  }
  // One text file goes as is; a VobSub .idx and .sub chosen together go as a pair.
  const pickSubtitleFiles = async (list: FileList | null) => {
    const files = list ? Array.from(list) : []
    const plan = planSubtitleFiles(files)
    if (plan.kind === 'error') return toast('error', plan.message)
    if (plan.kind === 'single') return pickSubtitleFile(files[plan.index])
    try {
      const [idx, pics] = [files[plan.idx], files[plan.sub]]
      if (!idx || !pics) return
      if (inTauri) await api.addVobSubPacked(await packVobSub(idx, pics))
      else await api.addVobSub(idx.name, await fileToBase64(idx), pics.name, await fileToBase64(pics))
      toast('ok', `Loaded ${idx.name.replace(/\.idx$/i, '')} (VobSub)`)
    } catch (e) {
      fail(e)
    }
  }
  const controlsProps = {
    onMouseEnter: () => (overControls.current = true),
    onMouseLeave: () => (overControls.current = false),
    onClick: (e: React.MouseEvent) => e.stopPropagation(),
    onDoubleClick: (e: React.MouseEvent) => e.stopPropagation(),
  }

  return (
    // The app shell (with its <main>) isn't drawn in video mode, so the player is the page's main landmark itself.
    <main className={`vo${hidden ? ' idle' : ''}${pausedIdle ? ' paused-idle' : ''}${drawer ? ' drawer-open' : ''}`} aria-label="Video player" onMouseMove={wake} onClick={onSurfaceClick} onDoubleClick={onSurfaceDouble}>
      <div className="vo-top" {...controlsProps}>
        <button className="icon-btn vo-back" onClick={leave} aria-label="Back" title="Back (Esc)"><Icon.ChevronLeft /></button>
        <div className="vo-title">
          <div className="t">{np.summary.name}</div>
          <div className="s">
            {np.summary.mediaType === 'series'
              ? [np.videoTitle, np.streamLabel].filter(Boolean).join(' • ')
              : [np.streamLabel, np.providerName].filter(Boolean).join(' • ')}
          </div>
        </div>
        <div className="vo-top-end">
          <button className={`vo-pill${drawer ? ' on' : ''}`} onClick={() => { setPanel(false); setQuality(false); setCastMenu(false); setDrawer((d) => !d) }} aria-expanded={drawer}>
            <Icon.List /> {np.summary.mediaType === 'series' ? 'Episodes' : 'Sources'}
          </button>
        </div>
      </div>
      {drawer && np && <EpisodeDrawer np={np} onClose={() => setDrawer(false)} controlsProps={controlsProps} />}


      <div className="vo-dim" aria-hidden="true" />
      {pausedIdle && np && <PausedInfo np={np} />}
      {pausedIdle && <div className="vo-paused-tag" aria-hidden="true">Paused</div>}

      <div className="vo-center">
        {busy && <Spinner />}
        {!busy && s.state === 'paused' && !pausedIdle && (
          <div className="vo-bigplay"><Icon.Play /></div>
        )}
        {s.state === 'failed' && (
          <div className="vo-error" {...controlsProps}>
            <Icon.Alert />
            <strong>Playback failed</strong>
            <span>{s.error ?? 'The source could not be played.'}</span>
            <button className="btn sm" onClick={leave}>Choose another source</button>
          </div>
        )}
      </div>

      {stats && <StatsPanel s={s} />}

      {view && !panel && !drawer && <UpNext view={view} />}

      {quality && np && <QualityPicker np={np} positionMs={s.positionMs} onClose={() => setQuality(false)} fail={fail} controlsProps={controlsProps} />}

      {castMenu && np && <CastPicker np={np} positionMs={s.positionMs} onClose={() => setCastMenu(false)} fail={fail} controlsProps={controlsProps} />}

      {panel && (
        <div className="vo-pop" {...controlsProps} role="dialog" aria-label="Audio and subtitles">
          <h2><Icon.Audio aria-hidden="true" /> Audio</h2>
          {audio.length === 0 && <p className="muted">No audio tracks yet.</p>}
          {audio.map((t) => (
            <button key={t.id} className={`track-opt${t.selected ? ' on' : ''}`} onClick={() => api.selectAudio(t.id).catch(fail)} aria-pressed={t.selected}>
              <span className="radio" />
              {trackName(t)}
            </button>
          ))}
          <div className="delay">
            <span className="muted">Audio delay</span>
            <button className="btn sm" onClick={() => api.setAudioDelay((s.audioDelayMs ?? 0) - 50).catch(fail)}>−50ms<span className="sr-only"> audio earlier</span></button>
            <span className="val">{Math.round(s.audioDelayMs ?? 0)} ms</span>
            <button className="btn sm" onClick={() => api.setAudioDelay((s.audioDelayMs ?? 0) + 50).catch(fail)}>+50ms<span className="sr-only"> audio later</span></button>
            {(s.audioDelayMs ?? 0) !== 0 && <button className="btn ghost sm" onClick={() => api.setAudioDelay(0).catch(fail)}>Reset</button>}
          </div>
          <h2><Icon.Captions aria-hidden="true" /> Subtitles</h2>
          <button className={`track-opt${subsOff ? ' on' : ''}`} onClick={() => api.selectSubtitle(null).catch(fail)} aria-pressed={subsOff}>
            <span className="radio" /> Off
          </button>
          {subs.map((t) => (
            <button key={t.id} className={`track-opt${t.selected ? ' on' : ''}`} onClick={() => api.selectSubtitle(t.id).catch(fail)} aria-pressed={t.selected}>
              <span className="radio" />
              {trackName(t)}
            </button>
          ))}
          <button className="track-opt" onClick={() => fileInput.current?.click()}>
            <span className="radio" style={{ borderStyle: 'dashed' }} /> Add subtitle file…
          </button>
          <input
            ref={fileInput}
            type="file"
            accept=".srt,.ass,.ssa,.vtt,.sub,.idx"
            multiple
            hidden
            onChange={(e) => {
              void pickSubtitleFiles(e.target.files)
              e.target.value = ''
            }}
          />
          <SubtitleDelay delayMs={s.subtitleDelayMs} fail={fail} />
        </div>
      )}

      <div className="vo-bottom" {...controlsProps}>
        <SeekBar s={s} />
        <div className="vo-row">
          <div className="vo-group">
            <button className="icon-btn vo-main" onClick={() => togglePause(s).catch(fail)} aria-label={s.state === 'paused' ? 'Play' : 'Pause'}>
              {s.state === 'paused' ? <Icon.Play /> : <Icon.Pause />}
            </button>
            {hasNext && (
              <button className="icon-btn" onClick={goNext} disabled={nexting} aria-label="Next episode" title="Next episode (Shift+N)">
                {nexting ? <Spinner small /> : <Icon.SkipNext />}
              </button>
            )}
            <button className="icon-btn" onClick={() => skip(s, -10_000).catch(fail)} aria-label="Back 10 seconds"><Icon.Back10 /></button>
            <button className="icon-btn" onClick={() => skip(s, 10_000).catch(fail)} aria-label="Forward 10 seconds"><Icon.Fwd10 /></button>
            <VolumeControl volume={s.volume} muted={s.muted} fail={fail} />
            <span className="vo-time">{fmtTime(s.positionMs)} / {fmtTime(s.durationMs)}</span>
          </div>
          <div className="vo-group">
            <NetMeter s={s} always={stats} />
            <button className={`icon-btn${stats ? ' on' : ''}`} onClick={() => setStats((v) => !v)} aria-label="Playback stats" aria-pressed={stats} title="Playback stats (I)"><Icon.Info /></button>
            <span className="vo-state" aria-live="polite">{s.state !== 'playing' && s.state !== 'paused' && stateLabel(s.state)}</span>
            {np && (
              <button className={`icon-btn${quality ? ' on' : ''}`} onClick={() => { setPanel(false); setCastMenu(false); setQuality((q) => !q) }} aria-label="Video quality" aria-expanded={quality} title="Video quality"><Icon.Quality /></button>
            )}
            {np && castAvailable && (
              <button className={`icon-btn${castMenu || casting ? ' on' : ''}`} onClick={() => { setPanel(false); setQuality(false); setCastMenu((c) => !c) }} aria-label="Cast" aria-expanded={castMenu} title={casting ? `Casting to ${casting.device.friendlyName}` : 'Cast to a device'}><Icon.Cast /></button>
            )}
            <button ref={panelBtn} className={`icon-btn${panel ? ' on' : ''}`} onClick={() => { setQuality(false); setCastMenu(false); setDrawer(false); setPanel((p) => !p) }} aria-label="Audio and subtitles" aria-expanded={panel}><Icon.Captions /></button>
            <button className="icon-btn" onClick={miniPlayer} aria-label="Keep playing in the mini player" title="Mini player: keep playing while you browse"><Icon.PiP /></button>
            <button className="icon-btn" onClick={toggleFullscreen} aria-label={fullscreen ? 'Exit fullscreen' : 'Fullscreen'} title={fullscreen ? 'Exit fullscreen (F)' : 'Fullscreen (F)'}>
              {fullscreen ? <Icon.Shrink /> : <Icon.Expand />}
            </button>
          </div>
        </div>
      </div>
    </main>
  )
}
