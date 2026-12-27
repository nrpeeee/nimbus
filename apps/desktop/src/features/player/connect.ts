// Shared Nimbus Connect state: discovered/paired Nimbus screens and the live remote-control session.
import { useSyncExternalStore } from 'react'
import { api, onAppEvent } from '../../services/api'
import type { ConnectTarget, HandoffRequest, NowPlayingInfo, PlayerSnapshot, RemotePlaybackStatus } from '../../services/types'

interface ConnectStoreState {
  devices: ConnectTarget[]
  remote: RemotePlaybackStatus | null
  at: number
}

let state: ConnectStoreState = { devices: [], remote: null, at: 0 }
const listeners = new Set<() => void>()
let attached = false

function emit() {
  listeners.forEach((l) => l())
}

function set(next: Partial<ConnectStoreState>) {
  state = { ...state, ...next }
  emit()
}

export function attachConnectEvents() {
  if (attached) return
  attached = true
  void refreshConnectDevices()
  void api
    .connectStatus()
    .then((s) => {
      if (s.remoteControl) set({ remote: s.remoteControl, at: Date.now() })
    })
    .catch(() => {})
  onAppEvent((ev) => {
    if (ev.kind === 'connectChanged') {
      void refreshConnectDevices()
    } else if (ev.kind === 'remoteStatus') {
      set({ remote: ev.status, at: Date.now() })
    }
  })
}

export async function refreshConnectDevices(): Promise<void> {
  try {
    const devices = await api.connectDevices()
    set({ devices })
  } catch {
    /* ignore transient errors */
  }
}

export function useConnect(): ConnectStoreState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => state,
  )
}

export function remotePositionMs(r: RemotePlaybackStatus, at: number, now = Date.now()): number {
  const advanced = r.state === 'playing' ? Math.max(0, now - at) : 0
  const pos = r.positionMs + advanced
  return r.durationMs > 0 ? Math.min(pos, r.durationMs) : pos
}

/** Build a strictly URL-free HandoffRequest from what is playing locally. */
export function buildHandoffRequest(
  profileId: string,
  np: NowPlayingInfo,
  snapshot: PlayerSnapshot,
): HandoffRequest {
  const audioLang = snapshot.tracks.find((t) => t.kind === 'audio' && t.selected)?.lang ?? null
  const subtitleLang = snapshot.tracks.find((t) => t.kind === 'subtitle' && t.selected)?.lang ?? null
  return {
    profileId,
    target: {
      mediaType: np.summary.mediaType,
      id: np.summary.id,
      videoId: np.videoId ?? null,
    },
    providerHint: null,
    bingeGroup: np.bingeGroup ?? null,
    positionMs: Math.max(0, Math.round(snapshot.positionMs)),
    audioLang,
    subtitleLang,
    subDelayMs: Math.round(snapshot.subtitleDelayMs),
  }
}

export async function handoffToNimbus(device: ConnectTarget, np: NowPlayingInfo, snapshot: PlayerSnapshot): Promise<RemotePlaybackStatus> {
  attachConnectEvents()
  const profiles = await api.profiles().catch(() => null)
  const profileId = profiles?.activeId ?? 'default'
  const req = buildHandoffRequest(profileId, np, snapshot)
  // Answers once the video plays there; the core has then paused it here.
  const status = await api.connectHandoff(device.deviceId, req)
  set({ remote: status, at: Date.now() })
  return status
}

export async function sendRemoteAction(deviceId: string, action: Record<string, unknown>): Promise<void> {
  const status = await api.connectSendAction(deviceId, action)
  set({ remote: status, at: Date.now() })
}

export function clearRemoteControl(): void {
  set({ remote: null, at: 0 })
  void api.connectClearRemote().catch(() => {})
}
