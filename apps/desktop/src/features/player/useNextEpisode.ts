import { useCallback, useState } from 'react'
import { api, isAppError } from '../../services/api'
import type { NowPlayingInfo, StreamsView } from '../../services/types'
import { usePlayerActions, useToast } from '../../app/state'
import { playOnTv } from './cast'

type NextResult = 'started' | 'failed' | 'none'

// Sources for the next episode are fetched shortly before the current one ends,
// so "Play now" and auto-next don't wait on the add-ons. The promise is kept for
// a minute (the core keeps its own copy too).
const PREFETCH_TTL_MS = 60_000
const prefetched = new Map<string, { at: number; sources: Promise<StreamsView> }>()

function episodeSources(np: NowPlayingInfo, videoId: string): Promise<StreamsView> {
  const key = `${np.summary.id}|${videoId}`
  const hit = prefetched.get(key)
  if (hit && Date.now() - hit.at < PREFETCH_TTL_MS) return hit.sources
  const sources = api.streams({ mediaType: 'series', id: np.summary.id, videoId })
  prefetched.set(key, { at: Date.now(), sources })
  sources.catch(() => prefetched.delete(key)) // a failed fetch isn't kept
  return sources
}

/** Start fetching the next episode's sources in the background. */
export function prefetchNextEpisode(np: NowPlayingInfo) {
  if (np.nextVideo) episodeSources(np, np.nextVideo.id).catch(() => {})
}

/**
 * Start the next episode, preferring a source from the same binge group (same
 * provider release / quality) so it matches the current one. `none` means no
 * source could be played; `failed` means playback was refused (the player
 * has already shown why).
 */
export async function startNextEpisode(
  np: NowPlayingInfo,
  play: (streamId: string, fromStart: boolean) => Promise<boolean>,
): Promise<NextResult> {
  if (!np.nextVideo) return 'none'
  return startEpisode(np, np.nextVideo.id, play)
}

/** Start any episode of the series that is playing, with the same preference for the current binge group. */
export async function startEpisode(
  np: NowPlayingInfo,
  videoId: string,
  play: (streamId: string, fromStart: boolean) => Promise<boolean>,
): Promise<NextResult> {
  const res = await episodeSources(np, videoId)
  const playable = res.streams.filter((x) => x.playable)
  const same = np.bingeGroup ? playable.find((x) => x.stream.bingeGroup === np.bingeGroup) : undefined
  const pick = same ?? playable[0]
  if (!pick) return 'none'
  return (await playOnTv(() => play(pick.id, false))) ? 'started' : 'failed'
}

/** The "Next episode" button's behavior, shared by the overlay and the player page. */
export function useNextEpisode(np?: NowPlayingInfo | null) {
  const player = usePlayerActions()
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const goNext = useCallback(async () => {
    if (!np?.nextVideo || busy) return
    setBusy(true)
    try {
      if ((await startNextEpisode(np, player.play)) === 'none') toast('error', 'No playable source for the next episode')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not start the next episode')
    } finally {
      setBusy(false)
    }
  }, [np, busy, player.play, toast])
  return { hasNext: !!np?.nextVideo, busy, goNext }
}
