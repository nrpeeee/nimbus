import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { api, isAppError, onAppEvent } from '../services/api'
import type { AppError, AppEvent, NowPlayingInfo, PlayerView, Settings } from '../services/types'
import { AlertTriangle, CheckCircle2, Info, X } from 'lucide-react'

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
    let request: Promise<T>
    try {
      request = fn()
    } catch (e) {
      request = Promise.reject(e)
    }
    request
      .then((d) => id === seq.current && setData(d))
      .catch((e) => id === seq.current && setError(isAppError(e) ? e : { code: 'invalid', message: String(e) }))
      .finally(() => id === seq.current && setLoading(false))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps)
  useEffect(run, [run])
  // An answer that arrives after unmount is dropped.
  useEffect(
    () => () => {
      seq.current++
    },
    [],
  )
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
  const nextId = useRef(0)
  const timers = useRef(new Map<number, number>())
  const dismiss = useCallback((id: number) => {
    window.clearTimeout(timers.current.get(id))
    timers.current.delete(id)
    setList((l) => l.filter((t) => t.id !== id))
  }, [])
  const push = useCallback<PushToast>(
    (kind, text, ms) => {
      const id = ++nextId.current
      setList((l) => [...l.slice(-3), { id, kind, text }])
      timers.current.set(id, window.setTimeout(() => dismiss(id), ms ?? (kind === 'error' ? 7000 : kind === 'warn' ? 6000 : 3500)))
      return id
    },
    [dismiss],
  )
  useEffect(() => {
    const pending = timers.current
    return () => pending.forEach((t) => window.clearTimeout(t))
  }, [])
  return (
    <ToastCtx value={push}>
      <DismissCtx value={dismiss}>
      {children}
      {/* Present from the start: a live region added together with its content is often not announced. */}
      <div aria-live="polite" className="pointer-events-none fixed right-4 top-14 z-[300] flex w-[min(24rem,calc(100vw-3rem))] flex-col items-end gap-2">
        {list.map((t) => {
          const Glyph = t.kind === 'error' || t.kind === 'warn' ? AlertTriangle : t.kind === 'ok' ? CheckCircle2 : Info
          const tone = t.kind === 'error' ? 'text-danger' : t.kind === 'warn' ? 'text-warn' : t.kind === 'ok' ? 'text-ok' : 'text-accent-soft'
          return (
            <div
              key={t.id}
              role={t.kind === 'error' ? 'alert' : 'status'}
              className="pointer-events-auto flex w-full items-start gap-3 rounded-xl px-4 py-3 text-sm text-pearl nimbus-glass-elevated animate-pop"
            >
              <Glyph aria-hidden="true" className={`mt-0.5 h-4 w-4 flex-none ${tone}`} />
              <span className="min-w-0 flex-1 leading-snug">{t.text}</span>
              <button
                type="button"
                onClick={() => dismiss(t.id)}
                aria-label="Dismiss"
                className="-mr-1 flex h-6 w-6 flex-none cursor-pointer items-center justify-center rounded-md text-muted transition-colors hover:bg-white/[0.08] hover:text-pearl nimbus-focus"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </button>
            </div>
          )
        })}
      </div>
      </DismissCtx>
    </ToastCtx>
  )
}

// ───────── settings ─────────
// The app is dark only. The stored `theme` setting (synced, shared with other Nimbus apps) is kept but not read here.
interface SettingsCtx {
  settings: Settings | null
  /** Why the settings couldn't be read, while there are none to show. */
  error: AppError | null
  reload: () => void
  save: (s: Settings) => Promise<void>
}
const SettingsContext = createContext<SettingsCtx>({ settings: null, error: null, reload: () => {}, save: async () => {} })
export const useSettings = () => useContext(SettingsContext)

function SettingsProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<Settings | null>(null)
  const [error, setError] = useState<AppError | null>(null)
  // More contrast: chosen here, or asked for by the system.
  const highContrast = settings?.highContrast ?? false
  useEffect(() => {
    const wanted = window.matchMedia('(prefers-contrast: more)')
    const apply = () => {
      if (highContrast || wanted.matches) document.documentElement.dataset.contrast = 'more'
      else delete document.documentElement.dataset.contrast
    }
    apply()
    wanted.addEventListener('change', apply)
    return () => wanted.removeEventListener('change', apply)
  }, [highContrast])
  // A change shows at once, so the next one builds on it instead of undoing it. Saves go to the core one at a time,
  // and only the newest answer is applied.
  const saveSeq = useRef(0)
  const saveQueue = useRef<Promise<unknown>>(Promise.resolve())
  const saving = useRef(0)
  const reload = useCallback(() => {
    const at = saveSeq.current
    setError(null)
    api
      .settings()
      // Not over a change made here since asking, or one still on its way to the core.
      .then((v) => at === saveSeq.current && saving.current === 0 && setSettings(v))
      .catch((e) => setError(isAppError(e) ? e : { code: 'storage', message: String(e) }))
  }, [])
  useEffect(() => {
    document.documentElement.dataset.theme = 'dark'
    reload()
  }, [reload])
  const save = useCallback(async (s: Settings) => {
    const mine = ++saveSeq.current
    saving.current++
    setSettings(s)
    const request = saveQueue.current.then(() => api.saveSettings(s))
    saveQueue.current = request.catch(() => {})
    try {
      const saved = await request
      if (mine === saveSeq.current) setSettings(saved)
    } catch (e) {
      // Put back what is really stored.
      const stored = await api.settings().catch(() => null)
      if (stored && mine === saveSeq.current) setSettings(stored)
      throw e
    } finally {
      saving.current--
    }
  }, [])
  // Settings changed on another device and arrived through sync.
  useAppEvents((e) => {
    if (e.kind === 'settingsChanged') reload()
  })
  const value = useMemo(() => ({ settings, error, reload, save }), [settings, error, reload, save])
  return <SettingsContext value={value}>{children}</SettingsContext>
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
  state: PlayerView['snapshot']['state'] | null
}
const PlaybackSessionContext = createContext<PlaybackSession>({ loaded: false, nowPlaying: null, state: null })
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
    if (e.kind === 'playbackResumed') return refresh()
    if (e.kind !== 'player') return
    const ev = e.event
    setView((v) => {
      if (!v) return v
      const s = { ...v.snapshot }
      let chapters = v.chapters
      switch (ev.type) {
        case 'position':
          s.positionMs = ev.positionMs
          if (ev.durationMs > 0) s.durationMs = ev.durationMs
          break
        case 'stateChanged':
          s.state = ev.state
          if (ev.state === 'idle' || ev.state === 'ended') {
            s.swarmPeers = null
            s.swarmSeenPeers = null
            s.chapters = []
            chapters = []
          }
          break
        case 'tracksChanged':
          s.tracks = ev.tracks
          break
        case 'chaptersChanged':
          s.chapters = ev.chapters
          chapters = ev.chapters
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
        case 'swarmStats':
          s.swarmPeers = ev.connectedPeers
          s.swarmSeenPeers = ev.seenPeers
          s.netBytesPerSec = ev.bytesPerSec
          break
        case 'error':
          s.error = ev.message
          break
      }
      return { ...v, snapshot: s, chapters }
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
  const state = view?.snapshot.state ?? null
  const session = useMemo(() => ({ loaded, nowPlaying, state }), [loaded, nowPlaying, state])
  return (
    <PlayerActionsContext value={actions}>
      <PlaybackSessionContext value={session}>
        <PlayerContext value={value}>{children}</PlayerContext>
      </PlaybackSessionContext>
    </PlayerActionsContext>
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
