import { useEffect, useRef, useState } from 'react'
import type { Update } from '@tauri-apps/plugin-updater'
import { useToast } from '../../app/state'

/** Checking for, downloading and installing an update. Kept by the page, not the About tab, so an update that was
 * found or is installing isn't forgotten when you look at another tab. */
export function useUpdater() {
  const toast = useToast()
  const [updateState, setUpdateState] = useState<'idle' | 'checking' | 'installing'>('idle')
  const [pendingUpdate, setPendingUpdateState] = useState<Update | null>(null)
  const [updateProgress, setUpdateProgress] = useState<string | null>(null)

  // An update found by `check()` holds a native resource: let go of the one being replaced or dismissed. Closing
  // happens outside the state updater, which React may run twice.
  const held = useRef<Update | null>(null)
  const installing = useRef(false)
  const alive = useRef(true)
  const setPendingUpdate = (next: Update | null) => {
    const prev = held.current
    held.current = next
    if (prev && prev !== next) void prev.close().catch(() => {})
    setPendingUpdateState(next)
  }
  // Leaving Settings lets go of it too, except while it is installing.
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
      if (!installing.current) void held.current?.close().catch(() => {})
    }
  }, [])

  // Updates are signed; the app only installs one that matches the public key in its config.
  const checkForUpdates = async () => {
    setUpdateState('checking')
    try {
      const { check } = await import('@tauri-apps/plugin-updater')
      const found = await check()
      if (!alive.current) {
        void found?.close().catch(() => {})
        return
      }
      setPendingUpdate(found)
      if (!found) toast('ok', "You're on the latest version.")
    } catch (e) {
      const msg = e instanceof Error ? e.message : typeof e === 'string' ? e : 'unknown error'
      toast('error', `Couldn't check for updates: ${msg}`)
    } finally {
      setUpdateState('idle')
    }
  }
  const installUpdate = async () => {
    if (!pendingUpdate) return
    setUpdateState('installing')
    installing.current = true
    let total = 0
    let done = 0
    try {
      await pendingUpdate.downloadAndInstall((ev) => {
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
      // Settings was closed during the download: nothing else will let go of it.
      if (!alive.current) void pendingUpdate.close().catch(() => {})
      toast('error', `The update couldn't be installed: ${e instanceof Error ? e.message : String(e)}`)
      setUpdateState('idle')
      setUpdateProgress(null)
    }
  }

  return { updateState, pendingUpdate, setPendingUpdate, updateProgress, checkForUpdates, installUpdate }
}

export type Updater = ReturnType<typeof useUpdater>
