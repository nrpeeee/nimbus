// Shown instead of the app when the core couldn't start (most likely: the database can't be opened).
import { useState } from 'react'
import { FolderOpen, RefreshCw } from 'lucide-react'
import { api, isAppError } from '../services/api'
import type { StartupFailure } from '../services/types'
import { WindowFrame } from '../components/WindowControls'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM } from '../components/glass'
import { BTN_DANGER_SM } from '../features/settings/rows'

const WHAT: Record<StartupFailure['problem'], string> = {
  newerDatabase: 'Your Nimbus data was saved by a newer version of Nimbus. Install the latest version to use it again.',
  damagedDatabase: 'The Nimbus database is damaged and can\'t be opened.',
  other: 'Nimbus can\'t open its database right now. Another program may be using it, or the disk may be full.',
}

async function restart() {
  const { relaunch } = await import('@tauri-apps/plugin-process')
  await relaunch()
}

export function StartupError({ failure }: { failure: StartupFailure }) {
  const [confirming, setConfirming] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // Set once the database has been moved: from then on, only restarting is left to do.
  const [movedTo, setMovedTo] = useState<string | null>(null)

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true)
    setError(null)
    try {
      await work()
    } catch (e) {
      setError(isAppError(e) || e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }
  const startFresh = async () => {
    setMovedTo(await api.startupSetDatabaseAside())
    setConfirming(false)
    await restart()
  }

  return (
    <>
      <WindowFrame />
      <main className="flex min-h-screen items-center justify-center p-10">
        <div role="alert" className="w-full max-w-[600px] space-y-4 rounded-xl p-6 text-sm text-mist nimbus-glass">
          <h1 className="text-lg font-medium text-pearl">Nimbus couldn't start</h1>
          <p>{WHAT[failure.problem]}</p>
          <dl className="space-y-2 text-xs text-muted">
            <div>
              <dt className="font-medium">Details</dt>
              <dd className="select-text break-words font-mono">{failure.message}</dd>
            </div>
            <div>
              <dt className="font-medium">Data folder</dt>
              <dd className="select-text break-words font-mono">{failure.dataDir}</dd>
            </div>
          </dl>
          {movedTo ? (
            <p>Your old database is now <span className="select-text break-words font-mono text-xs">{movedTo}</span>. Restart Nimbus to begin with a new one.</p>
          ) : confirming ? (
            <div className="space-y-3 rounded-lg border border-danger/30 bg-danger/[0.08] p-4">
              <p>
                Nimbus will open empty: no library, history, profiles, extensions or settings, and you'll need to sign in to sync again. The old
                database is renamed and kept in the data folder.
              </p>
              <div className="flex gap-2">
                <button type="button" className={BTN_DANGER_SM} disabled={busy} onClick={() => void run(startFresh)}>
                  Set aside and start fresh
                </button>
                <button type="button" autoFocus className={BTN_GHOST_SM} disabled={busy} onClick={() => setConfirming(false)}>
                  Cancel
                </button>
              </div>
            </div>
          ) : null}
          {error && <p className="text-danger">{error}</p>}
          <div className="flex flex-wrap gap-2">
            <button type="button" className={BTN_PRIMARY_SM} disabled={busy} onClick={() => void run(restart)}>
              <RefreshCw className="h-4 w-4" aria-hidden="true" /> {movedTo ? 'Restart Nimbus' : 'Try again'}
            </button>
            <button type="button" className={BTN_GLASS_SM} disabled={busy} onClick={() => void run(api.startupOpenDataFolder)}>
              <FolderOpen className="h-4 w-4" aria-hidden="true" /> Open data folder
            </button>
            {failure.problem !== 'other' && !movedTo && !confirming && (
              <button type="button" className={BTN_GHOST_SM} disabled={busy} onClick={() => setConfirming(true)}>
                Start fresh…
              </button>
            )}
          </div>
        </div>
      </main>
    </>
  )
}
