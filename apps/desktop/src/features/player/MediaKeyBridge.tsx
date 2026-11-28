import { useEffect, useRef } from 'react'
import { onMediaKey } from '../../services/api'
import { usePlaybackSession } from '../../app/state'
import { useNextEpisode } from './useNextEpisode'

/**
 * Lets the keyboard's Next-track key (and headphone buttons) start the next episode. The system media
 * controls live in the Rust shell, which can't start an episode itself, so it sends an event here. Mounted
 * once for the whole app so it works from any page, not only the player.
 */
export function MediaKeyBridge() {
  const { nowPlaying } = usePlaybackSession()
  const { hasNext, goNext } = useNextEpisode(nowPlaying)
  const latest = useRef({ hasNext, goNext })
  latest.current = { hasNext, goNext }

  useEffect(
    () =>
      onMediaKey((key) => {
        if (key === 'next' && latest.current.hasNext) void latest.current.goNext()
      }),
    [],
  )
  return null
}
