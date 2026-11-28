// "Up next" card: near the end of an episode, offer the next one and play it
// after a countdown, preferring a source from the same binge group (same
// provider release / quality) so the next episode matches the current one.
import { useCallback, useEffect, useRef, useState } from 'react'
import { isAppError } from '../../services/api'
import { episodeLabel } from '../../services/format'
import type { PlayerView } from '../../services/types'
import { usePlayerActions, useSettings, useToast } from '../../app/state'
import { Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { prefetchNextEpisode, startNextEpisode } from './useNextEpisode'

const COUNTDOWN_S = 10

/** Seconds before the end at which the card appears. */
function showAt(durationMs: number): number {
  // Credits on a full episode vs. a short clip.
  return durationMs > 10 * 60_000 ? 40 : 20
}

export function UpNext({ view }: { view: PlayerView }) {
  const { settings } = useSettings()
  const { play } = usePlayerActions()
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
    remainingS <= showAt(s.durationMs)

  // Fetch the next episode's sources ahead of time, a little before the card appears.
  const prefetchNow = !!settings?.autoplayNext && !!next && !!currentVideo && s.state !== 'failed' && remainingS <= showAt(s.durationMs) + 30
  useEffect(() => {
    if (prefetchNow && np) prefetchNextEpisode(np)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [prefetchNow, currentVideo])

  const playNext = useCallback(async () => {
    if (!np || !next || busy) return
    setBusy(true)
    try {
      if ((await startNextEpisode(np, play)) === 'none') {
        toast('error', 'No playable source for the next episode')
        setDismissedFor(currentVideo)
      }
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not start the next episode')
      setDismissedFor(currentVideo)
    } finally {
      setBusy(false)
    }
  }, [np, next, busy, play, toast, currentVideo])

  // Position updates re-render this several times a second, so the countdown
  // runs on its own interval and calls the latest playNext through a ref.
  const playNextRef = useRef(playNext)
  playNextRef.current = playNext
  const paused = s.state === 'paused'

  const left = countdown.video === currentVideo ? countdown.left : COUNTDOWN_S
  useEffect(() => {
    if (!visible || busy || paused) return
    const t = window.setInterval(
      () => setCountdown((c) => (c.video === currentVideo ? { video: c.video, left: c.left - 1 } : { video: currentVideo, left: COUNTDOWN_S - 1 })),
      1000,
    )
    return () => window.clearInterval(t)
  }, [visible, busy, paused, currentVideo])

  // Countdown finished, or the episode is about to end before it could. Some streams stop a few seconds before their
  // stated length, so reaching "ended" counts as well.
  const nearEnd = remainingS <= 2
  const endedEarly = !!settings?.autoplayNext && !!next && !!currentVideo && dismissedFor !== currentVideo && s.state === 'ended'
  useEffect(() => {
    if (!busy && ((visible && (left <= 0 || nearEnd)) || endedEarly)) playNextRef.current()
  }, [visible, busy, left, nearEnd, endedEarly])


  if (!visible || !next) return null
  const label = episodeLabel(next.season, next.episode)
  return (
    <div className="upnext" role="dialog" aria-label="Up next" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
      <div className="k">Up next{s.state === 'paused' ? '' : ` in ${Math.max(0, left)}s`}</div>
      <div className="t">{label ? `${label} · ` : ''}{next.title}</div>
      <div className="s">{np?.summary.name}</div>
      <div className="bar"><span style={{ width: `${((COUNTDOWN_S - left) / COUNTDOWN_S) * 100}%` }} /></div>
      <div className="actions">
        <button className="btn primary sm" onClick={playNext} disabled={busy}>
          {busy ? <Spinner small /> : <Icon.Play />} Play now
        </button>
        <button className="btn ghost sm" onClick={() => setDismissedFor(currentVideo)} disabled={busy}>Cancel</button>
      </div>
    </div>
  )
}
