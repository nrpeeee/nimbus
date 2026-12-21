import { useEffect, useRef } from 'react'
import { api } from '../../services/api'
import type { PlayerSnapshot } from '../../services/types'
import { skip, togglePause } from './controls'

interface Hotkeys {
  s?: PlayerSnapshot
  fail: (e: unknown) => void
  /** Called on every key, to show hidden controls. */
  wake?: () => void
  /** ↑ ↓ change the volume (over the video; on the controls page they scroll). */
  volumeKeys?: boolean
  /** On the controls page, keys typed in a dialog, panel or slider belong to it. */
  page?: boolean
  onInfo: () => void
  onNext?: () => void
  onFullscreen?: () => void
  onEscape?: () => void
}

/**
 * The player's keyboard: Space/K pause, ← → 10 s, ↑ ↓ volume, M mute, I info, Shift+N next episode, F fullscreen,
 * Escape back out. One listener for the player's lifetime, reading the newest values from a ref, because the
 * snapshot changes several times a second while playing.
 */
export function useHotkeys(h: Hotkeys) {
  const latest = useRef(h)
  latest.current = h
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const { s, fail, wake, volumeKeys, page, onInfo, onNext, onFullscreen, onEscape } = latest.current
      if (!s) return
      const target = e.target as HTMLElement | null
      if (target?.closest('input,select,textarea')) return
      // A dialog over the whole window owns every key, on both players.
      if (target?.closest('[data-overlay]')) return
      if (page && target?.closest('[role=slider],[role="dialog"]')) return
      // Over the video, a panel keeps the arrows to itself; letters such as I still work, to close it again.
      if (e.key.startsWith('Arrow') && target?.closest('[role="dialog"]')) return
      wake?.()
      // Space on a focused button presses that button instead of pausing the video.
      if ((e.key === ' ' || e.key === 'k') && target?.closest('button,a,[role="slider"],[role="tab"]')) return
      switch (e.key) {
        case ' ':
        case 'k':
          e.preventDefault()
          togglePause(s).catch(fail)
          break
        case 'ArrowLeft':
          e.preventDefault()
          skip(s, -10_000).catch(fail)
          break
        case 'ArrowRight':
          e.preventDefault()
          skip(s, 10_000).catch(fail)
          break
        case 'ArrowUp':
          if (!volumeKeys) return
          e.preventDefault()
          api.setVolume(Math.min(130, s.volume + 5)).catch(fail)
          break
        case 'ArrowDown':
          if (!volumeKeys) return
          e.preventDefault()
          api.setVolume(Math.max(0, s.volume - 5)).catch(fail)
          break
        case 'm':
          api.setMuted(!s.muted).catch(fail)
          break
        case 'i':
          onInfo()
          break
        case 'N': // Shift+N
          if (onNext) {
            e.preventDefault()
            onNext()
          }
          break
        case 'f':
          onFullscreen?.()
          break
        case 'Escape':
          onEscape?.()
          break
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])
}
