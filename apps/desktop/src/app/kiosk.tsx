import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { useLocation } from 'react-router-dom'
import { api } from '../services/api'
import type { KioskConfig, KioskLockMode, KioskLockView, KioskSystemStatus, PlaybackState } from '../services/types'
import { useAppEvents, usePlaybackSession } from './state'

const PREVIEW_STORAGE_KEY = 'nimbus.kiosk'
const STATUS_POLL_MS = 10_000

/**
 * Poll kiosk hardware/network status only when kiosk mode is active on a supported platform,
 * and pause polling during active media playback unless the user is viewing Settings.
 */
export function shouldPollKioskStatus(params: {
  enabled: boolean
  systemControlsSupported: boolean
  playbackState: PlaybackState | null
  pathname: string
}): boolean {
  if (!params.enabled || !params.systemControlsSupported) return false
  const playbackActive =
    params.playbackState === 'playing' || params.playbackState === 'buffering' || params.playbackState === 'resolving'
  if (playbackActive && params.pathname !== '/settings') return false
  return true
}

/** Read the local dev/preview flag that lets testers preview Appliance Mode without setting `NIMBUS_KIOSK=1`. */
export function readKioskPreview(): boolean {
  if (import.meta.env.VITE_NIMBUS_KIOSK === '1' || import.meta.env.VITE_NIMBUS_KIOSK === 'true') return true
  try {
    return typeof localStorage !== 'undefined' && localStorage.getItem(PREVIEW_STORAGE_KEY) === '1'
  } catch {
    return false
  }
}

export function writeKioskPreview(enabled: boolean): void {
  try {
    if (typeof localStorage === 'undefined') return
    if (enabled) localStorage.setItem(PREVIEW_STORAGE_KEY, '1')
    else localStorage.removeItem(PREVIEW_STORAGE_KEY)
  } catch {
    /* storage unavailable */
  }
}

export interface KioskContextValue {
  /** Appliance / Kiosk mode is active (either via `NIMBUS_KIOSK=1` or the preview flag). */
  enabled: boolean
  /** True specifically when `NIMBUS_KIOSK=1` is set in the environment. */
  fromEnv: boolean
  /** True when the user/developer toggled the local preview flag. */
  previewEnabled: boolean
  /** True on Linux where `nmcli` / `bluetoothctl` / `brightnessctl` / `wpctl` / `systemctl` are available. */
  systemControlsSupported: boolean
  /** Latest Wi-Fi, battery, brightness, and audio system status. */
  status: KioskSystemStatus | null
  /** Current Settings/Extensions PIN lock state. */
  lock: KioskLockView | null
  /** Toggle the local preview flag (only effective when `NIMBUS_KIOSK=1` is not set). */
  setPreviewEnabled: (enabled: boolean) => void
  /** Force-refresh hardware/network status immediately. */
  refreshStatus: () => void
  /** Unlock Extensions and System settings for this session using the configured PIN. */
  unlockWithPin: (pin: string) => Promise<KioskLockView>
  /** Immediately re-lock Extensions and System settings. */
  relock: () => Promise<KioskLockView>
  /** Update the PIN lock configuration (off, profile PIN, or caregiver PIN). */
  configureLock: (params: {
    mode: KioskLockMode
    profileId?: string | null
    newPin?: string | null
    currentPin?: string | null
  }) => Promise<KioskLockView>
  refreshLock: () => void
}

const DEFAULT_LOCK: KioskLockView = { enabled: false, mode: 'off', profileId: null, profileName: null, unlocked: true }

const KioskContext = createContext<KioskContextValue>({
  enabled: false,
  fromEnv: false,
  previewEnabled: false,
  systemControlsSupported: false,
  status: null,
  lock: DEFAULT_LOCK,
  setPreviewEnabled: () => {},
  refreshStatus: () => {},
  unlockWithPin: async () => DEFAULT_LOCK,
  relock: async () => DEFAULT_LOCK,
  configureLock: async () => DEFAULT_LOCK,
  refreshLock: () => {},
})

export const useKiosk = () => useContext(KioskContext)

export function KioskProvider({ children }: { children: ReactNode }) {
  const loc = useLocation()
  const { state: playbackState } = usePlaybackSession()
  const [config, setConfig] = useState<KioskConfig | null>(null)
  const [previewEnabled, setPreviewState] = useState<boolean>(readKioskPreview)
  const [status, setStatus] = useState<KioskSystemStatus | null>(null)
  const [lock, setLock] = useState<KioskLockView | null>(null)

  useEffect(() => {
    let live = true
    api
      .kioskConfig()
      .then((c) => live && setConfig(c))
      .catch(() => {})
    return () => {
      live = false
    }
  }, [])

  const refreshLock = useCallback(() => {
    api
      .kioskLockStatus()
      .then(setLock)
      .catch(() => setLock(DEFAULT_LOCK))
  }, [])

  useEffect(() => {
    refreshLock()
  }, [refreshLock])

  useAppEvents((e) => {
    if (e.kind === 'profileChanged') refreshLock()
  })

  const fromEnv = Boolean(config?.envEnabled)
  const enabled = fromEnv || previewEnabled
  const systemControlsSupported = Boolean(config?.systemControlsSupported)

  useEffect(() => {
    if (typeof document === 'undefined') return
    if (enabled) document.documentElement.dataset.kiosk = '1'
    else delete document.documentElement.dataset.kiosk
    return () => {
      delete document.documentElement.dataset.kiosk
    }
  }, [enabled])

  const refreshStatus = useCallback(() => {
    if (!systemControlsSupported) return
    api
      .kioskSystemStatus()
      .then(setStatus)
      .catch(() => {})
  }, [systemControlsSupported])

  const shouldPoll = shouldPollKioskStatus({
    enabled,
    systemControlsSupported,
    playbackState,
    pathname: loc.pathname,
  })

  useEffect(() => {
    if (!shouldPoll) return
    refreshStatus()
    const id = window.setInterval(refreshStatus, STATUS_POLL_MS)
    return () => window.clearInterval(id)
  }, [shouldPoll, refreshStatus])

  const setPreviewEnabled = useCallback((next: boolean) => {
    writeKioskPreview(next)
    setPreviewState(next)
  }, [])

  const unlockWithPin = useCallback(async (pin: string) => {
    const view = await api.kioskLockVerify(pin)
    setLock(view)
    return view
  }, [])

  const relock = useCallback(async () => {
    const view = await api.kioskLockRelock()
    setLock(view)
    return view
  }, [])

  const configureLock = useCallback(
    async (params: { mode: KioskLockMode; profileId?: string | null; newPin?: string | null; currentPin?: string | null }) => {
      const view = await api.kioskLockConfigure(params)
      setLock(view)
      return view
    },
    [],
  )

  const value = useMemo<KioskContextValue>(
    () => ({
      enabled,
      fromEnv,
      previewEnabled,
      systemControlsSupported,
      status,
      lock,
      setPreviewEnabled,
      refreshStatus,
      unlockWithPin,
      relock,
      configureLock,
      refreshLock,
    }),
    [enabled, fromEnv, previewEnabled, systemControlsSupported, status, lock, setPreviewEnabled, refreshStatus, unlockWithPin, relock, configureLock, refreshLock],
  )

  return <KioskContext.Provider value={value}>{children}</KioskContext.Provider>
}
