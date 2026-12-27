import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { Update } from '@tauri-apps/plugin-updater'
import { useKiosk } from '../../app/kiosk'
import { useToast } from '../../app/state'
import { api, inTauri } from '../../services/api'
import type { InstallInfo } from '../../services/types'

/** Installs the app can't replace itself get told how to update instead of an Install button that would fail. */
export function manualUpdateHint(kind: InstallInfo['kind'] | string | undefined): string {
  switch (kind) {
    case 'flatpak':
      return 'Download the new .flatpak from the release page and install it over this one.'
    case 'arch':
      return 'Update Nimbus through your Arch package manager or AUR helper, or rebuild with makepkg -si.'
    case 'package':
      return 'Install the new package from the release page, or update through your package manager.'
    case 'portable':
      return 'Download the new portable zip from the release page and replace the old folder. Your data folder is kept.'
    default:
      return 'Download the new version from the release page.'
  }
}

export interface Updater {
  updateState: 'idle' | 'checking' | 'installing'
  pendingUpdate: Update | null
  setPendingUpdate: (next: Update | null) => void
  updateProgress: string | null
  installInfo: InstallInfo | null
  popupDismissed: boolean
  dismissPopup: () => void
  checkForUpdates: (options?: { silent?: boolean }) => Promise<void>
  installUpdate: () => Promise<void>
}

const UpdaterCtx = createContext<Updater | null>(null)

function useUpdaterState(): Updater {
  const toast = useToast()
  const kiosk = useKiosk()
  const [updateState, setUpdateState] = useState<'idle' | 'checking' | 'installing'>('idle')
  const [pendingUpdate, setPendingUpdateState] = useState<Update | null>(null)
  const [updateProgress, setUpdateProgress] = useState<string | null>(null)
  const [installInfo, setInstallInfo] = useState<InstallInfo | null>(null)
  const [installLoaded, setInstallLoaded] = useState(!inTauri)
  const [popupDismissed, setPopupDismissed] = useState(false)

  // An update found by `check()` holds a native resource: let go of the one being replaced or dismissed. Closing
  // happens outside the state updater, which React may run twice.
  const held = useRef<Update | null>(null)
  const busy = useRef(false)
  const installing = useRef(false)
  const alive = useRef(true)
  const dismissedVersion = useRef<string | null>(null)
  const startupChecked = useRef(false)

  const setPendingUpdate = useCallback((next: Update | null) => {
    const prev = held.current
    held.current = next
    if (prev && prev !== next) void prev.close().catch(() => {})
    setPendingUpdateState(next)
  }, [])

  const dismissPopup = useCallback(() => {
    dismissedVersion.current = held.current?.version ?? null
    setPopupDismissed(true)
  }, [])

  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
      if (!installing.current) void held.current?.close().catch(() => {})
    }
  }, [])

  useEffect(() => {
    if (!inTauri) return
    let cancelled = false
    api
      .installInfo()
      .then((info) => {
        if (!cancelled) setInstallInfo(info)
      })
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setInstallLoaded(true)
      })
    return () => {
      cancelled = true
    }
  }, [])

  // Updates are signed; the app only installs one that matches the public key in its config.
  const checkForUpdates = useCallback(
    async (options?: { silent?: boolean }) => {
      if (!inTauri || busy.current || installing.current) return
      const silent = options?.silent ?? false
      busy.current = true
      setUpdateState('checking')
      try {
        const { check } = await import('@tauri-apps/plugin-updater')
        const found = await check()
        if (!alive.current) {
          void found?.close().catch(() => {})
          return
        }
        setPendingUpdate(found)
        if (found) {
          if (!silent || dismissedVersion.current !== found.version) {
            dismissedVersion.current = null
            setPopupDismissed(false)
          }
        } else if (!silent) {
          toast('ok', "You're on the latest version.")
        }
      } catch (e) {
        if (!silent) {
          const msg = e instanceof Error ? e.message : typeof e === 'string' ? e : 'unknown error'
          toast('error', `Couldn't check for updates: ${msg}`)
        }
      } finally {
        busy.current = false
        if (alive.current) setUpdateState('idle')
      }
    },
    [setPendingUpdate, toast],
  )

  // Automatic silent check once at desktop startup (skipped in Nimbus OS kiosk mode, which uses RAUC A/B).
  useEffect(() => {
    if (!inTauri || !installLoaded || startupChecked.current) return
    startupChecked.current = true
    if (kiosk.fromEnv || installInfo?.kind === 'nimbusOs') return
    void checkForUpdates({ silent: true })
  }, [installLoaded, installInfo, kiosk.fromEnv, checkForUpdates])

  const installUpdate = useCallback(async () => {
    const target = held.current
    if (!target || !installInfo?.canSelfUpdate || installing.current) return
    setUpdateState('installing')
    installing.current = true
    let total = 0
    let done = 0
    try {
      await target.downloadAndInstall((ev) => {
        if (ev.event === 'Started') total = ev.data.contentLength ?? 0
        else if (ev.event === 'Progress') {
          done += ev.data.chunkLength
          setUpdateProgress(total ? `${Math.min(100, Math.round((done / total) * 100))}%` : `${(done / 1_048_576).toFixed(1)} MB`)
        }
      })
      const { relaunch } = await import('@tauri-apps/plugin-process')
      await relaunch()
    } catch (e) {
      installing.current = false
      // Unmounted during the download: nothing else will let go of it.
      if (!alive.current) void target.close().catch(() => {})
      toast('error', `The update couldn't be installed: ${e instanceof Error ? e.message : String(e)}`)
      if (alive.current) {
        setUpdateState('idle')
        setUpdateProgress(null)
      }
    }
  }, [installInfo, toast])

  return useMemo(
    () => ({
      updateState,
      pendingUpdate,
      setPendingUpdate,
      updateProgress,
      installInfo,
      popupDismissed,
      dismissPopup,
      checkForUpdates,
      installUpdate,
    }),
    [updateState, pendingUpdate, setPendingUpdate, updateProgress, installInfo, popupDismissed, dismissPopup, checkForUpdates, installUpdate],
  )
}

/** Keeps updater state at the app shell level so startup checks, the update popup, and Settings → About stay in sync. */
export function UpdaterProvider({ children }: { children: ReactNode }) {
  const updater = useUpdaterState()
  return <UpdaterCtx value={updater}>{children}</UpdaterCtx>
}

export function useUpdater(): Updater {
  const ctx = useContext(UpdaterCtx)
  if (!ctx) throw new Error('useUpdater must be used inside UpdaterProvider')
  return ctx
}
