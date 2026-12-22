// Chromecast: the commands live in the desktop shell (src-tauri/src/casting). Only available inside Tauri.
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export interface CastDevice {
  id: string
  friendlyName: string
  modelName: string
  ip: string
  port: number
}

/** `'current'` is the video the player has open: the app resolves and checks its address itself, the page never sends one. */
export type CastSource = 'current' | { youTube: { videoId: string } }

export interface CastMediaRequest {
  source: CastSource
  title?: string
  posterUrl?: string
  contentType?: string
  /** An external subtitle the player has loaded (the `source` of its track); anything else is refused. */
  subtitle?: { source: string; language?: string; label?: string }
  startPositionSecs?: number
  /** Send the video through FFmpeg (fragmented MP4, AAC audio). Links ending in .mkv do this by themselves when FFmpeg is found. */
  useFfmpegRemux?: boolean
  /** Use FFmpeg when it is installed, otherwise play the file as it is. */
  preferFfmpegRemux?: boolean
  /** With remuxing, also re-encode the video to H.264 (only 1st to 3rd generation Chromecasts need it). */
  transcodeVideoToH264?: boolean
}

export interface CastStatus {
  deviceId: string
  appId: string
  playerState: 'IDLE' | 'BUFFERING' | 'PLAYING' | 'PAUSED' | string
  currentTime: number
  duration: number | null
  volumeLevel: number
  isMuted: boolean
  idleReason: string | null
}

export const castService = {
  startDiscovery: () => invoke<void>('start_cast_discovery'),
  stopDiscovery: () => invoke<void>('stop_cast_discovery'),
  getDevices: () => invoke<CastDevice[]>('get_cast_devices'),
  loadMedia: (deviceId: string, request: CastMediaRequest) => invoke<void>('cast_load_media', { deviceId, request }),
  play: () => invoke<void>('cast_play'),
  pause: () => invoke<void>('cast_pause'),
  seek: (positionSecs: number) => invoke<void>('cast_seek', { positionSecs }),
  setVolume: (level: number, muted: boolean) => invoke<void>('cast_set_volume', { level, muted }),
  stop: () => invoke<void>('cast_stop'),
  onDevices: (cb: (devices: CastDevice[]) => void): Promise<UnlistenFn> => listen<CastDevice[]>('cast://devices-updated', (e) => cb(e.payload)),
  onStatus: (cb: (status: CastStatus) => void): Promise<UnlistenFn> => listen<CastStatus>('cast://playback-status', (e) => cb(e.payload)),
  /** The cast ended without being asked to: the TV is gone, the video finished or something else took the TV over. */
  onEnded: (cb: (ended: { deviceId: string }) => void): Promise<UnlistenFn> => listen<{ deviceId: string }>('cast://session-ended', (e) => cb(e.payload)),
}

/** The shell's cast errors arrive as `{ code, message }`; anything else is shown as is. */
export function castErrorMessage(e: unknown): string {
  if (typeof e === 'object' && e !== null && 'message' in e) {
    const msg = (e as { message: unknown }).message
    if (typeof msg === 'string' && msg.trim()) return msg
  }
  return typeof e === 'string' && e.trim() ? e : 'Casting failed'
}
