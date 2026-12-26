// Full-window player UI drawn over embedded video (Windows). The page itself is transparent here, so mpv's video
// shows through everywhere except the controls. Controls hide after a few idle seconds while playing.
import { useCallback, useEffect, useRef, useState, type FocusEvent, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent } from 'react'
import { useNavigate } from 'react-router-dom'
import { AlertTriangle, Bookmark, ChevronLeft, Compass, Home, ListVideo, Maximize2, Menu, Minimize2, Play, Puzzle, Settings, SlidersHorizontal } from 'lucide-react'
import { api } from '../../services/api'
import { titleHref } from '../../services/format'
import { usePlayer } from '../../app/state'
import { usePlayerFail } from './usePlayerFail'
import { useFocusTrap } from '../../components/a11y'
import { Spinner } from '../../components/ui'
import { BTN_GLASS_SM } from '../../components/glass'
import { WindowControls, customFrame } from '../../components/WindowControls'
import { KioskStatusBadge } from '../../components/KioskStatusBadge'
import { useKiosk } from '../../app/kiosk'
import { UpNext } from './UpNext'
import { SkipChapterPill } from './SkipChapterPill'
import { NetMeter } from './NetMeter'
import { QualityPicker } from './QualityPicker'
import { CastPicker } from './CastPicker'
import { castAvailable, stopCasting, useCast } from './cast'
import { EpisodesPanel, InfoPanel, TracksPanel } from './panels'
import { ControlBar, PlayerTitle, type PlayerPanel } from './ControlBar'
import { PBTN, PCIRCLE, PICON, pill } from './parts'
import { useNextEpisode } from './useNextEpisode'
import { stateLabel, togglePause } from './controls'
import { useHotkeys } from './useHotkeys'

const IDLE_MS = 2800

const MENU = [
  { to: '/', label: 'Home', icon: Home },
  { to: '/discover', label: 'Discover', icon: Compass },
  { to: '/library', label: 'Library', icon: Bookmark },
  { to: '/addons', label: 'Extensions', icon: Puzzle },
  { to: '/settings', label: 'Settings', icon: Settings },
] as const

export function VideoOverlay() {
  const { view } = usePlayer()
  const kiosk = useKiosk()
  const nav = useNavigate()
  const fail = usePlayerFail()
  const [idle, setIdle] = useState(false)
  const [panel, setPanel] = useState<PlayerPanel>(null)
  const casting = useCast().active
  const [fullscreen, setFullscreen] = useState(false)
  const [menu, setMenu] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  const overControls = useRef(false)
  const focusInControls = useRef(false)
  const clickTimer = useRef<number | undefined>(undefined)
  const menuBtn = useRef<HTMLButtonElement>(null)
  const menuNav = useRef<HTMLElement>(null)

  const s = view?.snapshot
  const np = view?.nowPlaying
  const backHref = useRef<string | null>(null)
  if (np && !backHref.current) backHref.current = titleHref(np.summary.mediaType, np.summary.id, np.summary.providerId)
  const next = useNextEpisode(np)

  // Show controls, then hide them again after a pause in mouse/keyboard activity.
  const wake = useCallback(() => {
    setIdle(false)
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => {
      if (!overControls.current && !focusInControls.current) setIdle(true)
    }, IDLE_MS)
  }, [])
  useEffect(() => {
    wake()
    return () => window.clearTimeout(timer.current)
  }, [wake])

  // A panel closed while the pointer was on it never gets its mouse-leave, which would keep the controls up for good.
  const mainRef = useRef<HTMLElement>(null)
  useEffect(() => {
    if (panel) return
    overControls.current = !!mainRef.current?.querySelector(':scope > header:hover, :scope > footer:hover')
    wake()
  }, [panel, wake])
  // The menu isn't drawn in fullscreen, so it mustn't stay "open" there and swallow the next Escape.
  useEffect(() => {
    if (fullscreen) setMenu(false)
  }, [fullscreen])

  const playing = s?.state === 'playing'
  const hidden = idle && playing && !panel && !menu

  const leave = useCallback(async () => {
    if (fullscreen && !kiosk.fromEnv) await api.fullscreen(false).catch(() => {})
    // Leaving the player ends a cast too, or the TV would carry on with nothing to control it.
    await stopCasting(false)
    await api.stop().catch(() => {})
    nav(backHref.current ?? '/', { replace: true })
  }, [fullscreen, kiosk.fromEnv, nav])

  const toggleFullscreen = useCallback(() => {
    if (kiosk.fromEnv) return
    api.fullscreen().then(setFullscreen).catch(fail)
  }, [fail, kiosk.fromEnv])

  // A pending single-click pause must not fire after the player is gone.
  useEffect(() => () => window.clearTimeout(clickTimer.current), [])

  useHotkeys({
    s,
    chapters: view?.chapters ?? s?.chapters,
    fail,
    wake,
    volumeKeys: true,
    onInfo: () => setPanel((p) => (p === 'info' ? null : 'info')),
    onNext: next.hasNext ? next.goNext : undefined,
    onFullscreen: kiosk.fromEnv ? undefined : toggleFullscreen,
    onEscape: () => {
      if (menu) setMenu(false)
      else if (fullscreen && !kiosk.fromEnv) api.fullscreen(false).then(setFullscreen).catch(fail)
      else void leave()
    },
  })

  if (!s || !np) return <main aria-label="Video player" className="fixed inset-0" />

  const busy = s.state === 'buffering' || s.state === 'resolving' || (s.state === 'playing' && s.durationMs === 0)
  const series = np.summary.mediaType === 'series' && !!np.videoId

  // Single click toggles pause; double click toggles fullscreen.
  const onSurfaceClick = () => {
    // A click on the picture while something is open closes that, rather than pausing the video.
    if (menu || panel) {
      setMenu(false)
      setPanel(null)
      return
    }
    window.clearTimeout(clickTimer.current)
    clickTimer.current = window.setTimeout(() => togglePause(s).catch(fail), 220)
  }
  const onSurfaceDouble = () => {
    window.clearTimeout(clickTimer.current)
    toggleFullscreen()
  }
  const controlsProps = {
    onMouseEnter: () => (overControls.current = true),
    onMouseLeave: () => (overControls.current = false),
    onFocus: () => {
      focusInControls.current = true
      wake()
    },
    onBlur: (e: FocusEvent<HTMLElement>) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
        focusInControls.current = false
        wake()
      }
    },
    onClick: (e: MouseEvent) => e.stopPropagation(),
    onDoubleClick: (e: MouseEvent) => e.stopPropagation(),
  }
  const toggle = (p: Exclude<PlayerPanel, null>) => {
    setMenu(false)
    setPanel((cur) => (cur === p ? null : p))
  }
  const fade = `transition-[opacity,translate] duration-300 ease-out ${hidden ? 'pointer-events-none opacity-0' : 'opacity-100'}`
  const panelPos = 'absolute bottom-28 right-4'
  const floatBottom = `transition-[bottom] duration-300 ease-out ${hidden ? 'bottom-6' : 'bottom-28'}`
  const close = () => setPanel(null)

  return (
    // The app shell (with its <main>) isn't drawn in video mode, so the player is the page's main landmark itself.
    <main
      ref={mainRef}
      aria-label="Video player"
      className={`fixed inset-0 z-50 select-none overflow-hidden text-pearl [color-scheme:dark] ${hidden ? 'cursor-none' : ''}`}
      onMouseMove={wake}
      onClick={onSurfaceClick}
      onDoubleClick={onSurfaceDouble}
    >
      {/* The header doubles as the title bar on Windows: its empty space drags the window. */}
      <header
        {...controlsProps}
        data-tauri-drag-region
        className={`absolute inset-x-0 top-0 z-20 flex items-center justify-between gap-4 bg-linear-to-b from-black/90 via-black/55 to-transparent px-4 pb-12 pt-1.5 [text-shadow:0_1px_2px_rgba(0,0,0,0.75)] ${fade} ${hidden ? '-translate-y-3' : ''}`}
      >
        {/* Left controls keep full breathing room; only the right cluster reserves space for the Windows frame buttons. */}
        <div className="relative flex min-w-0 flex-1 basis-0 items-center gap-2">
          <button type="button" onClick={leave} aria-label="Back" title="Back" className={PCIRCLE}>
            <ChevronLeft className="h-5 w-5" aria-hidden="true" />
          </button>
          {!fullscreen && (
            <button
              ref={menuBtn}
              type="button"
              onClick={() => (setPanel(null), setMenu((m) => !m))}
              aria-label="Menu"
              aria-expanded={menu}
              aria-haspopup="menu"
              aria-controls="player-nav-menu"
              title="Menu"
              className={`${PCIRCLE} ${menu ? 'bg-white/[0.16]' : ''}`}
            >
              <Menu className="h-[18px] w-[18px]" aria-hidden="true" />
            </button>
          )}
          {menu && !fullscreen && <PlayerNavMenu menuRef={menuNav} onNavigate={(to) => nav(to)} onClose={() => setMenu(false)} />}
        </div>

        <PlayerTitle np={np} />

        <div className={`flex min-w-0 flex-1 basis-0 items-center justify-end gap-3 ${customFrame && !fullscreen && !kiosk.enabled ? 'pr-[138px]' : ''}`}>
          {series ? (
            <button type="button" onClick={() => toggle('episodes')} aria-expanded={panel === 'episodes'} className={pill(panel === 'episodes')}>
              <ListVideo className="h-4 w-4" aria-hidden="true" /> Episodes
            </button>
          ) : (
            <button type="button" onClick={() => toggle('sources')} aria-expanded={panel === 'sources'} className={pill(panel === 'sources')}>
              <SlidersHorizontal className="h-4 w-4" aria-hidden="true" /> Sources
            </button>
          )}
          {kiosk.enabled && <KioskStatusBadge />}
        </div>
        {/* Fullscreen hides them: the picture should have nothing pinned over it. */}
        {!fullscreen && !kiosk.enabled && <WindowControls className="absolute right-0 top-0" />}
      </header>

      <div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center">
        {busy && <Spinner />}
        {!busy && s.state === 'paused' && (
          <div className="flex h-16 w-16 items-center justify-center rounded-full nimbus-glass animate-pop">
            <Play className="ml-1 h-6 w-6 fill-pearl text-pearl" aria-hidden="true" />
          </div>
        )}
        {s.state === 'failed' && (
          <div {...controlsProps} role="alert" className="pointer-events-auto flex max-w-sm flex-col items-center gap-2 rounded-xl p-6 text-center nimbus-glass-elevated">
            <AlertTriangle className="h-6 w-6 text-danger" aria-hidden="true" />
            <strong className="text-sm font-medium text-pearl">Playback failed</strong>
            <span className="text-xs leading-relaxed text-muted">{s.error ?? 'The source could not be played.'}</span>
            <button type="button" className={`${BTN_GLASS_SM} mt-2`} onClick={leave}>
              Choose another source
            </button>
          </div>
        )}
      </div>

      {panel === 'info' && <InfoPanel np={np} s={s} onClose={close} controlsProps={controlsProps} className={panelPos} />}
      {panel === 'sources' && <QualityPicker np={np} positionMs={s.positionMs} onClose={close} fail={fail} controlsProps={controlsProps} className={panelPos} />}
      {panel === 'cast' && <CastPicker np={np} positionMs={s.positionMs} onClose={close} fail={fail} controlsProps={controlsProps} className={panelPos} />}
      {panel === 'tracks' && <TracksPanel s={s} onClose={close} fail={fail} controlsProps={controlsProps} className={panelPos} />}
      {panel === 'episodes' && <EpisodesPanel np={np} onClose={close} fail={fail} controlsProps={controlsProps} className={panelPos} />}

      {view && <UpNext view={view} suspended={!!panel} className={`absolute right-4 z-30 ${floatBottom}`} />}
      <SkipChapterPill
        chapters={view?.chapters ?? s.chapters}
        positionMs={s.positionMs}
        durationMs={s.durationMs}
        next={next}
        fail={fail}
        suspended={!!panel}
        className={`absolute left-4 z-30 ${floatBottom}`}
      />

      <footer
        {...controlsProps}
        className={`absolute inset-x-0 bottom-0 z-20 space-y-3 bg-linear-to-t from-black/95 via-black/70 to-transparent px-4 pb-3 pt-16 [text-shadow:0_1px_2px_rgba(0,0,0,0.75)] ${fade} ${hidden ? 'translate-y-3' : ''}`}
      >
        <ControlBar
          s={s}
          np={np}
          fail={fail}
          next={next}
          panel={panel}
          onPanel={toggle}
          castAvailable={castAvailable}
          castLabel={casting ? `Casting to ${casting.device.friendlyName}` : undefined}
          status={
            <>
              <NetMeter s={s} always={panel === 'info'} />
              <span className="text-xs text-mist" aria-live="polite">
                {s.state !== 'playing' && stateLabel(s.state)}
              </span>
            </>
          }
          extra={
            !kiosk.fromEnv && (
              <button
                type="button"
                onClick={toggleFullscreen}
                aria-label={fullscreen ? 'Exit fullscreen' : 'Fullscreen'}
                aria-pressed={fullscreen}
                title={fullscreen ? 'Exit fullscreen (F)' : 'Fullscreen (F)'}
                className={PBTN}
              >
                {fullscreen ? <Minimize2 className={PICON} aria-hidden="true" /> : <Maximize2 className={PICON} aria-hidden="true" />}
              </button>
            )
          }
        />
      </footer>
    </main>
  )
}

/** Keyboard-trapped player navigation menu with ArrowUp/ArrowDown/Home/End navigation. */
function PlayerNavMenu({
  menuRef,
  onNavigate,
  onClose,
}: {
  menuRef: React.RefObject<HTMLElement | null>
  onNavigate: (to: string) => void
  onClose: () => void
}) {
  useFocusTrap(menuRef)
  const onKeyDown = (e: ReactKeyboardEvent<HTMLElement>) => {
    const items = Array.from(menuRef.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? [])
    if (items.length === 0) return
    const at = items.indexOf(document.activeElement as HTMLButtonElement)
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      e.stopPropagation()
      items[(at + 1 + items.length) % items.length]?.focus()
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      e.stopPropagation()
      items[(at - 1 + items.length) % items.length]?.focus()
    } else if (e.key === 'Home') {
      e.preventDefault()
      e.stopPropagation()
      items[0]?.focus()
    } else if (e.key === 'End') {
      e.preventDefault()
      e.stopPropagation()
      items[items.length - 1]?.focus()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      onClose()
    }
  }
  return (
    <nav
      ref={menuRef}
      id="player-nav-menu"
      data-player-menu
      role="menu"
      aria-label="Menu"
      onKeyDown={onKeyDown}
      className="absolute left-0 top-10 z-30 w-56 space-y-0.5 rounded-xl p-1 nimbus-glass-elevated animate-pop"
    >
      {MENU.map(({ to, label, icon: I }) => (
        <button
          key={to}
          type="button"
          role="menuitem"
          onClick={() => onNavigate(to)}
          className="flex h-8 w-full cursor-pointer items-center gap-3 rounded-lg px-3 text-[13px] text-mist transition-colors hover:bg-white/[0.08] hover:text-pearl nimbus-focus"
        >
          <I className="h-4 w-4" aria-hidden="true" />
          {label}
        </button>
      ))}
      <p className="px-3 pb-1 pt-2 text-[11px] text-muted">Playback keeps going in the mini player</p>
    </nav>
  )
}
