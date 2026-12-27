import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router-dom'
import { Download, Info, X } from 'lucide-react'
import { useKiosk } from '../app/kiosk'
import { usePlaybackSession } from '../app/state'
import { inTauri } from '../services/api'
import type { InstallInfo } from '../services/types'
import { manualUpdateHint, useUpdater } from '../features/settings/updater'
import { useFocusTrap } from './a11y'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM, TAG_ACCENT } from './glass'
import { Notice, Spinner } from './ui'

export interface UpdatePopupVisibilityInput {
  isTauri: boolean
  isNimbusOs: boolean
  hasPendingUpdate: boolean
  popupDismissed: boolean
  isPlaying: boolean
  pathname: string
}

const BOILERPLATE_NOTES = [
  /^see the assets below to download and install\.?$/i,
  /^see the assets to download this version and install\.?$/i,
]

/** Drops empty or generic GitHub release-page boilerplate so the in-app notes box only shows real change summaries. */
export function sanitizeUpdateNotes(notes: string | null | undefined): string | null {
  const trimmed = notes?.trim()
  if (!trimmed) return null
  if (BOILERPLATE_NOTES.some((re) => re.test(trimmed))) return null
  return trimmed
}

/** Pure visibility predicate so startup popup & playback-suppression rules stay unit-testable. */
export function shouldShowUpdatePopup(input: UpdatePopupVisibilityInput): boolean {
  if (!input.isTauri || input.isNimbusOs) return false
  if (!input.hasPendingUpdate || input.popupDismissed) return false
  if (input.isPlaying || input.pathname === '/player') return false
  return true
}

export interface UpdateDialogProps {
  version: string
  currentVersion?: string
  notes?: string | null
  installInfo: InstallInfo | null
  updateState: 'idle' | 'checking' | 'installing'
  updateProgress: string | null
  onInstall: () => void
  onLater: () => void
}

/** Nimbus-styled update popup: Install + Later for self-updatable installs; notice-only for Arch/Flatpak/etc. */
export function UpdateDialog({
  version,
  currentVersion,
  notes,
  installInfo,
  updateState,
  updateProgress,
  onInstall,
  onLater,
}: UpdateDialogProps) {
  const panel = useRef<HTMLDivElement>(null)
  useFocusTrap(panel)
  const installing = updateState === 'installing'
  const canSelfUpdate = Boolean(installInfo?.canSelfUpdate)

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !installing) {
        e.preventDefault()
        onLater()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [installing, onLater])

  const cleanNotes = sanitizeUpdateNotes(notes)

  return (
    <div
      data-overlay
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-[2px] animate-fade"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !installing) onLater()
      }}
    >
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby="nimbus-update-title"
        data-nav-scope
        className="w-full max-w-[440px] space-y-4 rounded-[14px] p-5 shadow-float nimbus-glass-elevated animate-pop"
      >
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-start gap-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-white/[0.06] text-accent-soft">
              {canSelfUpdate ? (
                <Download className="h-5 w-5" aria-hidden="true" />
              ) : (
                <Info className="h-5 w-5" aria-hidden="true" />
              )}
            </div>
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h2 id="nimbus-update-title" className="text-base font-medium text-pearl">
                  Update available
                </h2>
                <span className={TAG_ACCENT}>v{version}</span>
              </div>
              <p className="mt-0.5 text-xs text-muted">
                {currentVersion ? `You're currently on v${currentVersion}.` : 'A newer version of Nimbus is ready.'}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onLater}
            disabled={installing}
            aria-label="Close"
            className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl disabled:opacity-40 nimbus-focus"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        {canSelfUpdate ? (
          <p className="text-sm leading-relaxed text-mist">
            Nimbus will download the signed update and restart automatically when it's ready.
          </p>
        ) : (
          <Notice kind="info" title={`Nimbus v${version} is available`}>
            {manualUpdateHint(installInfo?.kind)}
          </Notice>
        )}

        {cleanNotes && (
          <div className="max-h-36 overflow-y-auto rounded-xl border border-white/10 bg-white/[0.03] px-3.5 py-2.5 text-xs leading-relaxed whitespace-pre-wrap text-mist">
            {cleanNotes}
          </div>
        )}

        <div className="flex justify-end gap-2 pt-1">
          {canSelfUpdate ? (
            <>
              <button type="button" className={BTN_GHOST_SM} onClick={onLater} disabled={installing}>
                Later
              </button>
              <button type="button" autoFocus className={BTN_PRIMARY_SM} onClick={onInstall} disabled={installing}>
                {installing ? <Spinner small /> : <Download className="h-4 w-4" aria-hidden="true" />}
                {installing ? `Installing${updateProgress ? ` ${updateProgress}` : '…'}` : 'Install'}
              </button>
            </>
          ) : (
            <button type="button" autoFocus className={BTN_GLASS_SM} onClick={onLater}>
              Later
            </button>
          )}
        </div>
      </div>
    </div>
  )
}

/**
 * Global startup update popup. Reuses the shared `UpdaterProvider` state and suppresses itself
 * during video playback so watching a title is never interrupted.
 */
export function UpdateModal() {
  const loc = useLocation()
  const kiosk = useKiosk()
  const { nowPlaying } = usePlaybackSession()
  const { pendingUpdate, installInfo, updateState, updateProgress, popupDismissed, dismissPopup, installUpdate } = useUpdater()

  const isNimbusOs = kiosk.fromEnv || installInfo?.kind === 'nimbusOs'
  const visible = shouldShowUpdatePopup({
    isTauri: inTauri,
    isNimbusOs,
    hasPendingUpdate: Boolean(pendingUpdate),
    popupDismissed,
    isPlaying: Boolean(nowPlaying),
    pathname: loc.pathname,
  })

  if (!visible || !pendingUpdate) return null

  return (
    <UpdateDialog
      version={pendingUpdate.version}
      currentVersion={pendingUpdate.currentVersion}
      notes={pendingUpdate.body}
      installInfo={installInfo}
      updateState={updateState}
      updateProgress={updateProgress}
      onInstall={() => void installUpdate()}
      onLater={dismissPopup}
    />
  )
}
