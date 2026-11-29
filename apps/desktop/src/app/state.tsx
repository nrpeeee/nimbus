import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { api, isAppError, onAppEvent } from '../services/api'
import type { AppError, AppEvent, NowPlayingInfo, PlayerView, Settings } from '../services/types'
import * as Icon from '../components/Icons'

// ───────── async data hook ─────────
export function useAsync<T>(fn: () => Promise<T>, deps: unknown[]) {
  const [data, setData] = useState<T | null>(null)
  const [error, setError] = useState<AppError | null>(null)
  const [loading, setLoading] = useState(true)
  const seq = useRef(0)
  const run = useCallback(() => {
    const id = ++seq.current
    setLoading(true)
    setError(null)
    fn()
      .then((d) => id === seq.current && setData(d))
      .catch((e) => id === seq.current && setError(isAppError(e) ? e : { code: 'invalid', message: String(e) }))
      .finally(() => id === seq.current && setLoading(false))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps)
  useEffect(run, [run])
  return { data, error, loading, reload: run, setData }
}

/** What `useAsync` gives back, for passing one down to a component. */
export type AsyncState<T> = ReturnType<typeof useAsync<T>>

// ───────── events ─────────
type Listener = (e: AppEvent) => void
const listeners = new Set<Listener>()
let unsub: (() => void) | null = null
export function useAppEvents(cb: Listener) {
  const ref = useRef(cb)
  ref.current = cb
  useEffect(() => {
    const l: Listener = (e) => ref.current(e)
    listeners.add(l)
    if (!unsub) unsub = onAppEvent((e) => listeners.forEach((x) => x(e)))
    return () => {
      listeners.delete(l)
      // The last listener is gone: stop listening to the backend too (a full remount or a hot reload would stack them).
      if (listeners.size === 0 && unsub) {
        unsub()
        unsub = null
      }
    }
  }, [])
}

// ───────── toasts ─────────
type ToastKind = 'ok' | 'info' | 'warn' | 'error'
interface Toast { id: number; kind: ToastKind; text: string }
type PushToast = (kind: ToastKind, text: string, ms?: number) => number
const ToastCtx = createContext<PushToast>(() => 0)
const DismissCtx = createContext<(id: number) => void>(() => {})
export const useToast = () => useContext(ToastCtx)

/**
 * Show a message while something is in progress ("Finding a working source… can take up to 40 seconds") and
 * remove it when the work ends. Messages like this used to be printed inline, where they landed in the middle of a
 * title's description or inside a menu. Every message now uses the same toast, so they all look and read alike.
 */
export function useBusyToast(busy: boolean, text: string, kind: ToastKind = 'info') {
  const push = useContext(ToastCtx)
  const dismiss = useContext(DismissCtx)
  useEffect(() => {
    if (!busy) return
    const id = push(kind, text, 120_000)
    return () => dismiss(id)
  }, [busy, text, kind, push, dismiss])
}

function Toasts({ children }: { children: ReactNode }) {
  const [list, setList] = useState<Toast[]>([])
  const dismiss = useCallback((id: number) => setList((l) => l.filter((t) => t.id !== id)), [])
  const push = useCallback<PushToast>((kind, text, ms) => {
    const id = Date.now() + Math.random()
    setList((l) => [...l.slice(-3), { id, kind, text }])
    setTimeout(() => setList((l) => l.filter((t) => t.id !== id)), ms ?? (kind === 'error' ? 7000 : kind === 'warn' ? 6000 : 3500))
    return id
  }, [])
  return (
    <ToastCtx.Provider value={push}>
      <DismissCtx.Provider value={dismiss}>
      {children}
      {/* Present from the start: a live region added together with its content is often not announced. */}
      <div className="toasts" aria-live="polite">
        {list.map((t) => (
          <div key={t.id} className={`toast ${t.kind}`} role={t.kind === 'error' ? 'alert' : 'status'}>
            <span aria-hidden="true" style={{ display: 'contents' }}>{t.kind === 'error' || t.kind === 'warn' ? <Icon.Alert /> : t.kind === 'ok' ? <Icon.Check /> : <Icon.Info />}</span>
            <span>{t.text}</span>
            <button className="x" onClick={() => setList((l) => l.filter((x) => x.id !== t.id))} aria-label="Dismiss"><Icon.X width={15} /></button>
          </div>
        ))}
      </div>
      </DismissCtx.Provider>
    </ToastCtx.Provider>
  )
}

// ───────── settings + theme ─────────
interface SettingsCtx { settings: Settings | null; save: (s: Settings) => Promise<void> }
const SettingsContext = createContext<SettingsCtx>({ settings: null, save: async () => {} })
export const useSettings = () => useContext(SettingsContext)

function applyTheme(theme: Settings['theme']) {
  const dark = theme === 'dark' || (theme === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches)
  document.documentElement.dataset.theme = dark ? 'dark' : 'light'
  try {
    localStorage.setItem('nimbus.theme', dark ? 'dark' : 'light')
  } catch {
    /* storage unavailable */
  }
}

function SettingsProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<Settings | null>(null)
  useEffect(() => {
    try {
      const t = localStorage.getItem('nimbus.theme')
      if (t) document.documentElement.dataset.theme = t
    } catch {
      /* storage unavailable */
    }
    api.settings().then((s) => {
      setSettings(s)
      applyTheme(s.theme)
    }).catch(() => {})
  }, [])
  useEffect(() => {
    if (settings?.theme !== 'system') return
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const h = () => applyTheme('system')
    mq.addEventListener('change', h)
    return () => mq.removeEventListener('change', h)
  }, [settings?.theme])
  const save = useCallback(async (s: Settings) => {
    const saved = await api.saveSettings(s)
    setSettings(saved)
    applyTheme(saved.theme)
  }, [])
  // Settings changed on another device and arrived through sync.
  useAppEvents((e) => {
    if (e.kind !== 'settingsChanged') return
    api.settings().then((s) => {
      setSettings(s)
      applyTheme(s.theme)
    }).catch(() => {})
  })
  const value = useMemo(() => ({ settings, save }), [settings, save])
  return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>
}

// ───────── player ─────────
interface PlayerCtx {
  view: PlayerView | null
  play: (streamId: string, fromStart: boolean) => Promise<boolean>
  refresh: () => void
}
const PlayerContext = createContext<PlayerCtx>({ view: null, play: async () => false, refresh: () => {} })
/** The full player view. It changes about twice a second while playing, and so does everything that reads it. */
export const usePlayer = () => useContext(PlayerContext)

// Most components only need to start playback, or to know what is playing. These two change rarely, so reading them
// doesn't re-render a component with every position update.
const PlayerActionsContext = createContext<Pick<PlayerCtx, 'play' | 'refresh'>>({ play: async () => false, refresh: () => {} })
export const usePlayerActions = () => useContext(PlayerActionsContext)

interface PlaybackSession {
  /** The first answer from the player has arrived. */
  loaded: boolean
  nowPlaying: NowPlayingInfo | null
}
const PlaybackSessionContext = createContext<PlaybackSession>({ loaded: false, nowPlaying: null })
export const usePlaybackSession = () => useContext(PlaybackSessionContext)

function PlayerProvider({ children }: { children: ReactNode }) {
  const [view, setView] = useState<PlayerView | null>(null)
  const toast = useToast()
  const refresh = useCallback(() => {
    api.playerState().then(setView).catch(() => {})
  }, [])
  useEffect(refresh, [refresh])

  useAppEvents((e) => {
    // Something Nimbus did on its own (for example switching to another source).
    if (e.kind === 'notice') return toast('info', e.message)
    if (e.kind !== 'player') return
    const ev = e.event
    setView((v) => {
      if (!v) return v
      const s = { ...v.snapshot }
      switch (ev.type) {
        case 'position':
          s.positionMs = ev.positionMs
          if (ev.durationMs > 0) s.durationMs = ev.durationMs
          break
        case 'stateChanged':
          s.state = ev.state
          break
        case 'tracksChanged':
          s.tracks = ev.tracks
          break
        case 'volumeChanged':
          s.volume = ev.volume
          s.muted = ev.muted
          break
        case 'subtitleDelayChanged':
          s.subtitleDelayMs = ev.delayMs
          break
        case 'audioDelayChanged':
          s.audioDelayMs = ev.delayMs
          break
        case 'netStats':
          s.netBytesPerSec = ev.bytesPerSec
          s.bufferedMs = ev.bufferedMs
          break
        case 'error':
          s.error = ev.message
          break
      }
      return { ...v, snapshot: s }
    })
    if (ev.type === 'error') toast('error', ev.message)
    // Session boundaries change now-playing info: re-read it.
    if (ev.type === 'closed' || (ev.type === 'stateChanged' && ['idle', 'ended', 'playing'].includes(ev.state))) refresh()
  })

  const play = useCallback(async (streamId: string, fromStart: boolean) => {
    try {
      setView(await api.play(streamId, fromStart))
      return true
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Playback failed')
      return false
    }
  }, [toast])

  const value = useMemo(() => ({ view, play, refresh }), [view, play, refresh])
  const actions = useMemo(() => ({ play, refresh }), [play, refresh])
  // Position updates replace `view` but keep this object, so the memo below holds until the session itself changes.
  const nowPlaying = view?.nowPlaying ?? null
  const loaded = view !== null
  const session = useMemo(() => ({ loaded, nowPlaying }), [loaded, nowPlaying])
  return (
    <PlayerActionsContext.Provider value={actions}>
      <PlaybackSessionContext.Provider value={session}>
        <PlayerContext.Provider value={value}>{children}</PlayerContext.Provider>
      </PlaybackSessionContext.Provider>
    </PlayerActionsContext.Provider>
  )
}

export function AppProviders({ children }: { children: ReactNode }) {
  return (
    <Toasts>
      <SettingsProvider>
        <PlayerProvider>{children}</PlayerProvider>
      </SettingsProvider>
    </Toasts>
  )
}
