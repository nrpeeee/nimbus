import { api } from '../../services/api'
import type { PlayerSnapshot } from '../../services/types'

export const isActive = (s?: PlayerSnapshot | null) => !!s && ['playing', 'paused', 'buffering', 'ready', 'resolving'].includes(s.state)

export function togglePause(s: PlayerSnapshot) {
  return s.state === 'paused' ? api.resume() : api.pause()
}

export function skip(s: PlayerSnapshot, deltaMs: number) {
  const max = s.durationMs > 0 ? s.durationMs - 1000 : Number.MAX_SAFE_INTEGER
  return api.seek(Math.min(max, Math.max(0, s.positionMs + deltaMs)))
}

export function stateLabel(state: string): string {
  return { playing: 'Playing', paused: 'Paused', buffering: 'Buffering', ended: 'Finished', failed: 'Failed', idle: 'Stopped', ready: 'Ready', resolving: 'Opening' }[state] ?? state
}
