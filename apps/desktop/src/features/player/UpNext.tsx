// "Up next" card: near the end of an episode, offer the next one and play it
// after a countdown, preferring a source from the same binge group (same
// provider release / quality) so the next episode matches the current one.
import { useCallback, useEffect, useRef, useState } from 'react'
import { isAppError } from '../../services/api'
import { episodeLabel } from '../../services/format'
import type { NowPlayingInfo, PlayerView } from '../../services/types'
import { usePlayerActions, useSettings, useToast } from '../../app/state'
import { Spinner } from '../../components/ui'
import { Play } from 'lucide-react'
import { BTN_GHOST_SM, BTN_PRIMARY_SM } from '../../components/glass'
import { prefetchNextEpisode, startNextEpisode } from './useNextEpisode'

const COUNTDOWN_S = 10

/** Seconds before the end at which the card appears. */
function showAt(durationMs: number, timing: NowPlayingInfo['upNext']): number {
  return durationMs > timing.shortUpToSecs * 1000 ? timing.leadSecs : timing.shortLeadSecs
}

/** `suspended` (a panel is open over it) hides the card and holds the countdown without forgetting a Cancel. */
export function UpNext({ view, suspended = false, className = '' }: { view: PlayerView; suspended?: boolean; className?: string }) {
  const { settings } = useSettings()
  const { refresh } = usePlayerActions()
  const toast = useToast()
  const np = view.nowPlaying
  const s = view.snapshot
  const next = np?.nextVideo
  const [dismissedFor, setDismissedFor] = useState<string | null>(null)
  // The countdown belongs to one episode, so a finished countdown can't carry
  // over and instantly skip the next episode too.
  const [countdown, setCountdown] = useState<{ video: string | null; left: number }>({ video: null, left: COUNTDOWN_S })
  const [busy, setBusy] = useState(false)

  const currentVideo = np?.videoId ?? null
  const remainingS = s.durationMs > 0 ? (s.durationMs - s.positionMs) / 1000 : Infinity
  const visible =
    !!settings?.autoplayNext &&
    !!next &&
    !!currentVideo &&
    dismissedFor !== currentVideo &&
    s.state !== 'failed' &&
    remainingS <= showAt(s.durationMs, np.upNext)

  // Fetch the next episode's sources ahead of time, a little before the card appears.
  const prefetchNow = !!settings?.autoplayNext && !!next && !!currentVideo && s.state !== 'failed' && remainingS <= showAt(s.durationMs, np.upNext) + 30
  useEffect(() => {
    if (prefetchNow) prefetchNextEpisode()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [prefetchNow, currentVideo])

  const playNext = useCallback(async () => {
    if (!np || !next || busy) return
    setBusy(true)
    try {
      const result = await startNextEpisode(refresh)
      if (result === 'none') toast('error', 'No playable source for the next episode')
      // `failed` has already been explained by the player; either way, don't try again on our own.
      if (result !== 'started') setDismissedFor(currentVideo)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not start the next episode')
      setDismissedFor(currentVideo)
    } finally {
      setBusy(false)
    }
  }, [np, next, busy, refresh, toast, currentVideo])

  // Position updates re-render this several times a second, so the countdown
  // runs on its own interval and calls the latest playNext through a ref.
  const playNextRef = useRef(playNext)
  playNextRef.current = playNext
  const paused = s.state === 'paused'

  const left = countdown.video === currentVideo ? countdown.left : COUNTDOWN_S
  useEffect(() => {
    if (!visible || busy || paused || suspended) return
    const t = window.setInterval(
      () => setCountdown((c) => (c.video === currentVideo ? { video: c.video, left: c.left - 1 } : { video: currentVideo, left: COUNTDOWN_S - 1 })),
      1000,
    )
    return () => window.clearInterval(t)
  }, [visible, busy, paused, suspended, currentVideo])

  // Countdown finished, or the episode is about to end before it could. Some streams stop a few seconds before their
  // stated length, so reaching "ended" counts as well.
  const nearEnd = remainingS <= 2
  const endedEarly = !!settings?.autoplayNext && !!next && !!currentVideo && dismissedFor !== currentVideo && s.state === 'ended'
  useEffect(() => {
    if (busy || suspended) return
    // Pausing on the last seconds must not skip ahead.
    if ((visible && !paused && (left <= 0 || nearEnd)) || endedEarly) playNextRef.current()
  }, [visible, busy, suspended, paused, left, nearEnd, endedEarly])

  if (!visible || !next || suspended) return null
  const label = episodeLabel(next.season, next.episode)
  return (
    <div
      role="dialog"
      aria-modal="false"
      aria-label="Up next"
      data-nav-scope
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault()
          e.stopPropagation()
          setDismissedFor(currentVideo)
        }
      }}
      className={`w-80 overflow-hidden rounded-xl p-4 nimbus-glass-elevated animate-rise ${className}`}
    >
      <span className="sr-only" role="status" aria-live="polite">
        Up next: {label ? `${label} ` : ''}{next.title}
      </span>
      <div className="text-xs text-muted">Up next{s.state === 'paused' ? '' : ` in ${Math.max(0, left)}s`}</div>
      <div className="mt-1 truncate text-sm font-medium text-pearl">
        {label ? `${label} · ` : ''}
        {next.title}
      </div>
      <div className="truncate text-xs text-muted">{np?.summary.name}</div>
      <div className="mt-3 h-0.5 overflow-hidden bg-white/15">
        <span className="block h-full origin-left bg-accent transition-transform duration-1000 ease-linear" style={{ transform: `scaleX(${(COUNTDOWN_S - left) / COUNTDOWN_S})` }} />
      </div>
      <div className="mt-3 flex items-center gap-2">
        <button type="button" data-nav className={BTN_PRIMARY_SM} onClick={playNext} disabled={busy}>
          {busy ? <Spinner small /> : <Play className="h-4 w-4 fill-current" aria-hidden="true" />} Play now
        </button>
        <button type="button" data-nav className={BTN_GHOST_SM} onClick={() => setDismissedFor(currentVideo)} disabled={busy}>
          Cancel
        </button>
      </div>
    </div>
  )
}
