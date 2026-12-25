// Persistent bottom remote-control bar shown while controlling another Nimbus screen.
import { useEffect, useState } from 'react'
import { MonitorSmartphone, Pause, Play, Search, Square, X } from 'lucide-react'
import { fmtTime, pct } from '../../services/format'
import { useToast } from '../../app/state'
import { TextField } from '../../components/controls'
import { clearRemoteControl, remotePositionMs, sendRemoteAction, useConnect } from './connect'
import { PBTN, SkipTenIcon } from './parts'

export function RemoteBar() {
  const { remote, at } = useConnect()
  const toast = useToast()
  const [tick, setTick] = useState(0)
  const [query, setQuery] = useState('')
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    if (!remote || remote.state !== 'playing') return
    const id = window.setInterval(() => setTick((t) => t + 1), 1000)
    return () => window.clearInterval(id)
  }, [remote])

  if (!remote) return null
  void tick
  const posMs = remotePositionMs(remote, at)
  const playing = remote.state === 'playing' || remote.state === 'buffering'

  const run = async (action: Record<string, unknown>) => {
    setBusy(true)
    try {
      await sendRemoteAction(remote.deviceId, action)
    } catch (e) {
      toast('error', (e as { message?: string })?.message ?? 'Could not reach remote screen')
    } finally {
      setBusy(false)
    }
  }

  const sendSearch = async () => {
    const q = query.trim()
    if (!q) return
    await run({ kind: 'sendSearchQuery', query: q })
    setQuery('')
    toast('ok', `Sent search to ${remote.deviceName}`)
  }

  return (
    <div
      role="region"
      aria-label={`Controlling ${remote.deviceName}`}
      className="fixed bottom-0 left-[var(--rail-w)] right-0 z-50 flex flex-col-reverse border-t border-accent/25 bg-panel animate-rise"
    >
      <div className="flex flex-wrap items-center gap-3 px-4 py-2">
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          <div className="flex h-8 w-8 flex-none items-center justify-center rounded-lg bg-accent/15 text-accent">
            <MonitorSmartphone className="h-4 w-4" aria-hidden="true" />
          </div>
          <div className="min-w-0">
            <div className="truncate text-xs font-medium text-pearl">
              {remote.title || 'Nimbus Connect'} · <span className="text-accent-soft">{remote.deviceName}</span>
            </div>
            <div className="text-[11px] tabular-nums text-muted">
              {remote.state[0]?.toUpperCase()}{remote.state.slice(1)}
              {remote.durationMs > 0 ? ` · ${fmtTime(posMs)} / ${fmtTime(remote.durationMs)}` : ''}
            </div>
          </div>
        </div>

        <div className="flex flex-none items-center gap-1">
          <button
            type="button"
            className={PBTN}
            disabled={busy}
            onClick={() => void run({ kind: 'seek', positionMs: Math.max(0, Math.round(posMs - 10_000)) })}
            aria-label="Back 10 seconds on TV"
          >
            <SkipTenIcon direction="back" />
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void run({ kind: playing ? 'pause' : 'resume' })}
            aria-label={playing ? 'Pause remote' : 'Resume remote'}
            className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-full bg-pearl text-canvas transition-colors hover:bg-white nimbus-focus"
          >
            {playing ? <Pause className="h-4 w-4 fill-current" aria-hidden="true" /> : <Play className="ml-0.5 h-4 w-4 fill-current" aria-hidden="true" />}
          </button>
          <button
            type="button"
            className={PBTN}
            disabled={busy}
            onClick={() => void run({ kind: 'seek', positionMs: Math.round(posMs + 10_000) })}
            aria-label="Forward 10 seconds on TV"
          >
            <SkipTenIcon direction="forward" />
          </button>
          <button
            type="button"
            className={`${PBTN} hover:!text-danger`}
            disabled={busy}
            onClick={() => void run({ kind: 'stop' })}
            aria-label="Stop remote playback"
          >
            <Square className="h-3.5 w-3.5 fill-current" aria-hidden="true" />
          </button>
        </div>

        <form
          className="hidden items-center gap-1.5 sm:flex"
          onSubmit={(e) => {
            e.preventDefault()
            void sendSearch()
          }}
        >
          <TextField
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Send search…"
            aria-label="Send search query to remote device"
            className="h-8 w-40 text-xs"
          />
          <button type="submit" className={PBTN} disabled={busy || !query.trim()} aria-label="Send search">
            <Search className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </form>

        <button type="button" className={PBTN} onClick={clearRemoteControl} aria-label="Close remote bar">
          <X className="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
      <div className="h-0.5 bg-white/10">
        <span className="block h-full bg-accent" style={{ width: `${pct(posMs, remote.durationMs)}%` }} />
      </div>
    </div>
  )
}
