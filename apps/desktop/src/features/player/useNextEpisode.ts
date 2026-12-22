import { useCallback, useState } from 'react'
import { api, isAppError } from '../../services/api'
import type { NowPlayingInfo } from '../../services/types'
import { usePlayerActions, useToast } from '../../app/state'
import { playOnTv } from './cast'

type NextResult = 'started' | 'failed' | 'none'

/** Start fetching the next episode's sources in the background. */
export function prefetchNextEpisode() {
  api.prefetchNextEpisode().catch(() => {})
}

/**
 * Start the episode `videoId` of the series that is playing (`null`: the next one). The core picks the source. `none`
 * means no source could be played; `failed` that something else was asked for meanwhile. Other problems are thrown.
 */
export async function startEpisode(videoId: string | null, refresh: () => void): Promise<NextResult> {
  let result: NextResult = 'failed'
  await playOnTv(async () => {
    const { outcome } = await api.playEpisode(videoId)
    result = outcome === 'started' ? 'started' : outcome === 'noSource' ? 'none' : 'failed'
    refresh()
    return result === 'started'
  })
  return result
}

export const startNextEpisode = (refresh: () => void) => startEpisode(null, refresh)

/** The "Next episode" button's behavior, shared by the overlay and the player page. */
export function useNextEpisode(np?: NowPlayingInfo | null) {
  const { refresh } = usePlayerActions()
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const goNext = useCallback(async () => {
    if (!np?.nextVideo || busy) return
    setBusy(true)
    try {
      if ((await startNextEpisode(refresh)) === 'none') toast('error', 'No playable source for the next episode')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not start the next episode')
    } finally {
      setBusy(false)
    }
  }, [np, busy, refresh, toast])
  return { hasNext: !!np?.nextVideo, busy, goNext }
}
