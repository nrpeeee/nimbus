// One cast session at a time, shared by the whole window: the devices found on the network and the one being cast to.
import { useSyncExternalStore } from 'react'
import { api, inTauri } from '../../services/api'
import { castErrorMessage, castService, type CastDevice, type CastSource, type CastStatus } from '../../services/cast'
import type { NowPlayingInfo, PlayerSnapshot } from '../../services/types'

export interface CastActive {
  device: CastDevice
  status: CastStatus | null
  /** When `status` arrived (`Date.now()`): the TV reports every couple of seconds, and the position moves in between. */
  at: number
}

/** Where the TV is now, in seconds. */
export function castPosition({ status, at }: Pick<CastActive, 'status' | 'at'>, now = Date.now()): number {
  if (!status) return 0
  const position = status.currentTime + (status.playerState === 'PLAYING' ? Math.max(0, now - at) / 1000 : 0)
  return status.duration ? Math.min(position, status.duration) : position
}

interface CastState {
  devices: CastDevice[]
  active: CastActive | null
}

let state: CastState = { devices: [], active: null }
const listeners = new Set<() => void>()
let attached = false

function set(next: Partial<CastState>) {
  state = { ...state, ...next }
  listeners.forEach((l) => l())
}

function attach() {
  if (attached || !inTauri) return
  attached = true
  // The listeners live as long as the window.
  void Promise.allSettled([
    castService.onDevices((devices) => set({ devices })),
    castService.onStatus((status) => {
      const a = state.active
      if (a && a.device.id === status.deviceId) set({ active: { ...a, status, at: Date.now() } })
    }),
    // The shell decides when a cast is over (it knows a replaced video from a finished one, and a silent device).
    castService.onEnded(({ deviceId }) => {
      if (connecting && deviceId === connectingTo) endedWhileConnecting = attempt
      if (state.active?.device.id === deviceId) set({ active: null })
    }),
  ]).then((results) => {
    if (results.every((r) => r.status === 'fulfilled')) return
    // The backend wasn't ready: drop those that did register, and try them all again at the next cast action.
    results.forEach((r) => r.status === 'fulfilled' && r.value())
    attached = false
  })
}

export function useCast(): CastState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => state,
  )
}

/** The cast under way, for code outside React. */
export const castNow = (): CastActive | null => state.active

/** Move the TV, and count the next press from there without waiting for it to report. */
export function castSeek(seconds: number) {
  const a = state.active
  if (a?.status) set({ active: { ...a, status: { ...a.status, currentTime: seconds }, at: Date.now() } })
  return castService.seek(seconds)
}

export const tvPlaying = ({ status }: CastActive) => status?.playerState === 'PLAYING' || status?.playerState === 'BUFFERING'

/** What the player's controls should show: the TV's state while casting, this computer's otherwise. */
export function shownSnapshot(s: PlayerSnapshot, active: CastActive | null): PlayerSnapshot {
  const tv = active?.status
  if (!active || !tv) return s
  return {
    ...s,
    state: tvPlaying(active) ? 'playing' : 'paused',
    positionMs: Math.round(castPosition(active) * 1000),
    durationMs: tv.duration ? Math.round(tv.duration * 1000) : s.durationMs,
    bufferedMs: 0,
    volume: Math.round(tv.volumeLevel * 100),
    muted: tv.isMuted,
  }
}

export const castAvailable = inTauri

/** Look for Chromecasts while the picker is open. */
export async function startDiscovery(): Promise<void> {
  attach()
  await castService.startDiscovery()
  set({ devices: await castService.getDevices() })
}

export function stopDiscovery(): void {
  void castService.stopDiscovery().catch(() => {})
}

// Bumped by every new cast and every stop, so a cast that is still connecting knows it has been called off.
let attempt = 0
let connecting = false
let connectingTo: string | null = null
let endedWhileConnecting = 0

/** Send what is playing to `device`, carrying on from the current position, and pause it here. */
export async function castTo(device: CastDevice, np: NowPlayingInfo, positionMs: number): Promise<void> {
  attach()
  const mine = ++attempt
  connecting = true
  connectingTo = device.id
  try {
    await connect(device, np, positionMs, mine)
  } finally {
    if (mine === attempt) connecting = false
  }
}

async function connect(device: CastDevice, np: NowPlayingInfo, positionMs: number, mine: number): Promise<void> {
  const target = await api.castTarget()
  // No address is sent: the app resolves the playing video's link and headers itself and checks them.
  const source: CastSource = 'current'
  const title = np.videoTitle ? `${np.summary.name} — ${np.videoTitle}` : np.summary.name
  const poster = np.summary.poster && /^https?:/i.test(np.summary.poster) ? np.summary.poster : undefined
  // The subtitle on screen, if it came from a file or link (those the TV can be handed; ones inside the video can't be).
  const view = await api.playerState().catch(() => null)
  const sub = view?.snapshot.tracks.find((t) => t.kind === 'subtitle' && t.selected && t.external && t.source)
  const subtitle = sub?.source
    ? { source: sub.source, language: sub.lang ?? undefined, label: sub.title ?? sub.lang ?? undefined }
    : undefined
  // Chromecasts reject Matroska: go through FFmpeg for those when it is there (a torrent's link has no file extension).
  const name = target.fileName?.toLowerCase()
  // Chromecasts reject Matroska over a plain link as well as from a torrent.
  const preferFfmpegRemux = target.torrent ? (name ? name.endsWith('.mkv') : true) : name ? name.endsWith('.mkv') : /\.mkv(?:$|[?#])/i.test(target.url)
  if (mine !== attempt) return
  await castService.loadMedia(device.id, {
    source,
    title,
    posterUrl: poster,
    subtitle,
    startPositionSecs: (view?.snapshot.positionMs ?? positionMs) / 1000,
    preferFfmpegRemux,
  })
  if (mine !== attempt) {
    // Called off while the TV was loading (and not replaced by a newer cast): stop it again.
    if (!connecting) await castService.stop().catch(() => {})
    return
  }
  // The TV let go before the load had returned: there is nothing to show as cast.
  if (endedWhileConnecting === mine) return
  set({ active: { device, status: null, at: Date.now() } })
  // The picture is on the TV now; stop it playing here too.
  await api.pause().catch(() => {})
}

/**
 * Start something else (`play`) while casting: it goes to the same TV, not to this computer's speakers.
 * Without a cast this is just `play`.
 */
export async function playOnTv(play: () => Promise<boolean>): Promise<boolean> {
  const device = state.active?.device
  if (!device) return play()
  if (!(await play())) return false
  // The player here is only needed to find the video; keep it quiet.
  await api.pause().catch(() => {})
  // The cast was stopped meanwhile: leave it paused here.
  if (state.active?.device.id !== device.id) return true
  const np = (await api.playerState()).nowPlaying
  if (!np) return true
  try {
    await castTo(device, np, 0)
  } catch (e) {
    // Don't leave the TV on the old video with the controls pointing at it.
    await stopCasting(false)
    throw e
  }
  return true
}

/** End the cast. `resumeHere` carries on playing on this computer from where the TV got to. */
export async function stopCasting(resumeHere: boolean): Promise<void> {
  if (!state.active && !connecting) return
  attempt++
  connecting = false
  if (!state.active) {
    await castService.stop().catch(() => {})
    return
  }
  const at = castPosition(state.active)
  set({ active: null })
  await castService.stop().catch(() => {})
  if (resumeHere) {
    if (at > 0) await api.seek(Math.round(at * 1000)).catch(() => {})
    await api.resume().catch(() => {})
  }
}

export { castErrorMessage }
