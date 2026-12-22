import { api } from '../../services/api'
import { castService } from '../../services/cast'
import type { PlayerSnapshot } from '../../services/types'
import { castNow, castSeek, shownSnapshot, stopCasting, tvPlaying } from './cast'

export const isActive = (s?: PlayerSnapshot | null) => !!s && ['playing', 'paused', 'buffering', 'ready', 'resolving'].includes(s.state)

// The player's controls. Each acts on what is actually playing: the TV while casting, this computer otherwise.

export function togglePause(s: PlayerSnapshot) {
  const tv = castNow()
  if (tv) return tvPlaying(tv) ? castService.pause() : castService.play()
  return s.state === 'paused' ? api.resume() : api.pause()
}

export function seek(positionMs: number) {
  return castNow() ? castSeek(positionMs / 1000) : api.seek(positionMs)
}

export function skip(s: PlayerSnapshot, deltaMs: number) {
  const tv = castNow()
  // The core adds up quick presses; a position from this page would lose them.
  if (!tv) return api.seekBy(deltaMs)
  const at = shownSnapshot(s, tv)
  const max = at.durationMs > 0 ? at.durationMs - 1000 : Number.MAX_SAFE_INTEGER
  return seek(Math.min(max, Math.max(0, at.positionMs + deltaMs)))
}

/** `volume` is a percentage; this computer goes up to 130, a TV to 100. */
export function setVolume(volume: number) {
  return castNow() ? castService.setVolume(Math.min(100, Math.max(0, volume)) / 100, false) : api.setVolume(Math.min(130, Math.max(0, volume)))
}

export function changeVolume(s: PlayerSnapshot, delta: number) {
  return setVolume(shownSnapshot(s, castNow()).volume + delta)
}

export function setMuted(muted: boolean) {
  const tv = castNow()
  return tv ? castService.setVolume(tv.status?.volumeLevel ?? 1, muted) : api.setMuted(muted)
}

export function toggleMute(s: PlayerSnapshot) {
  return setMuted(!shownSnapshot(s, castNow()).muted)
}

/** Stop means stop: on the TV too. */
export async function stopPlayback() {
  await stopCasting(false)
  await api.stop()
}

export function stateLabel(state: string): string {
  return { playing: 'Playing', paused: 'Paused', buffering: 'Buffering', ended: 'Finished', failed: 'Failed', idle: 'Stopped', ready: 'Ready', resolving: 'Opening' }[state] ?? state
}
