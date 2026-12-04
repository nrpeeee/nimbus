// The mini player: a floating glass bar over every page while something plays.
import { Link } from 'react-router-dom'
import { Maximize2, Pause, Play, Square } from 'lucide-react'
import { usePlayer, useToast } from '../../app/state'
import { fmtTime, pct } from '../../services/format'
import { api } from '../../services/api'
import { Art } from '../../components/ui'
import { BTN_GLASS_SM } from '../../components/glass'
import { skip, stateLabel, togglePause } from './controls'
import { PBTN, SkipTenIcon } from './parts'

export function StatePill({ state }: { state: string }) {
  const tone =
    state === 'playing'
      ? 'border-celeste/40 bg-celeste/15 text-celeste-soft'
      : state === 'failed'
        ? 'border-danger/40 bg-danger/10 text-danger'
        : state === 'buffering' || state === 'resolving'
          ? 'border-warn/40 bg-warn/10 text-warn'
          : 'border-white/10 bg-white/[0.05] text-mist'
  return (
    <span className={`inline-flex items-center gap-1.5 rounded-md border px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wider ${tone}`}>
      {state === 'playing' && (
        <span aria-hidden="true" className="flex h-2.5 items-end gap-px">
          {[0, 1, 2].map((i) => (
            <i key={i} className="block w-0.5 animate-pulse rounded-full bg-current" style={{ height: `${[60, 100, 40][i]}%`, animationDelay: `${i * 150}ms` }} />
          ))}
        </span>
      )}
      {stateLabel(state)}
    </span>
  )
}

export function NowPlayingBar() {
  const { view } = usePlayer()
  const toast = useToast()
  const np = view?.nowPlaying
  if (!view || !np) return null
  const s = view.snapshot
  const fail = (e: unknown) => toast('error', (e as { message?: string })?.message ?? 'Player command failed')
  const paused = s.state === 'paused'
  return (
    <div
      role="region"
      aria-label="Now playing"
      className="fixed bottom-4 left-[calc(var(--rail-w)+1.25rem)] right-5 z-40 overflow-hidden rounded-2xl nimbus-glass-elevated animate-[nimbus-rise_240ms_ease-out] lg:right-10"
    >
      <div className="flex items-center gap-3 px-3 py-2.5 sm:gap-4">
        <Link to="/player" className="flex min-w-0 flex-1 items-center gap-3 rounded-xl nimbus-focus">
          <div className="relative h-11 w-11 flex-none overflow-hidden rounded-lg bg-panel">
            <Art src={np.summary.poster} alt="" seed={np.summary.id} />
          </div>
          <div className="min-w-0">
            <div className="truncate text-sm font-semibold text-pearl">{np.summary.name}</div>
            <div className="flex min-w-0 items-center gap-2 text-xs text-muted">
              <StatePill state={s.state} />
              <span className="truncate">{np.videoTitle ?? np.streamLabel}</span>
            </div>
          </div>
        </Link>
        <div className="flex flex-none items-center gap-1">
          <button type="button" className={PBTN} onClick={() => skip(s, -10_000).catch(fail)} aria-label="Back 10 seconds">
            <SkipTenIcon direction="back" />
          </button>
          <button
            type="button"
            onClick={() => togglePause(s).catch(fail)}
            aria-label={paused ? 'Play' : 'Pause'}
            className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-full bg-pearl text-canvas transition-colors hover:bg-white nimbus-focus"
          >
            {paused ? <Play className="ml-0.5 h-4 w-4 fill-current" aria-hidden="true" /> : <Pause className="h-4 w-4 fill-current" aria-hidden="true" />}
          </button>
          <button type="button" className={PBTN} onClick={() => skip(s, 10_000).catch(fail)} aria-label="Forward 10 seconds">
            <SkipTenIcon direction="forward" />
          </button>
          <button type="button" className={`${PBTN} hover:!text-danger`} onClick={() => api.stop().catch(fail)} aria-label="Stop">
            <Square className="h-4 w-4 fill-current" aria-hidden="true" />
          </button>
        </div>
        <div className="hidden flex-none items-center gap-3 md:flex">
          <span className="text-xs font-medium tabular-nums text-mist">
            {fmtTime(s.positionMs)} / {fmtTime(s.durationMs)}
          </span>
          <Link className={BTN_GLASS_SM} to="/player">
            <Maximize2 className="h-3.5 w-3.5" aria-hidden="true" /> Controls
          </Link>
        </div>
      </div>
      <div className="h-0.5 bg-white/10">
        <span className="block h-full bg-celeste" style={{ width: `${pct(s.positionMs, s.durationMs)}%` }} />
      </div>
    </div>
  )
}
