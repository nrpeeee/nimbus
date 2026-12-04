import { useToast, type AsyncState } from '../../app/state'
import { ReportDialog } from '../../app/ReportDialog'
import { api, inTauri, isAppError } from '../../services/api'
import { fmtClock, fmtDate } from '../../services/format'
import type { AppStatus, CrashReport, EngineStatus, InstallInfo } from '../../services/types'
import { Masked } from '../../components/Masked'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM } from '../../components/glass'
import { Group, Row } from './rows'
import type { Updater } from './updater'

/** The end of a path, `…\\diagnostics\\nimbus-report-….txt`: enough to find it, without the user's folder names. */
function shortPath(path: string): string {
  const sep = path.includes('\\') ? '\\' : '/'
  const parts = path.split(/[\\/]/).filter(Boolean)
  return `…${sep}${parts.slice(-2).join(sep)}`
}


/** Installs the app can't replace itself get told how to update instead of a button that would fail. */
function manualUpdateHint(kind: string | undefined): string {
  switch (kind) {
    case 'flatpak':
      return 'Update it with “flatpak update”.'
    case 'package':
      return 'Install the new .deb or .rpm from the release page, or update through your package manager.'
    case 'portable':
      return 'Download the new portable zip from the release page and replace the old folder. Your data folder is kept.'
    default:
      return 'Download the new version from the release page.'
  }
}

export function AboutTab({ status, engine, crashes, install, updater, report }: {
  status: AsyncState<AppStatus>
  engine: AsyncState<EngineStatus>
  crashes: AsyncState<CrashReport[]>
  install: AsyncState<InstallInfo | null>
  updater: Updater
  /** The diagnostic report dialog, and the last report saved (kept by the page, like the updater). */
  report: { reportOpen: boolean; setReportOpen: (o: boolean) => void; reportFile: string | null; setReportFile: (f: string | null) => void }
}) {
  const toast = useToast()
  const { updateState, pendingUpdate, setPendingUpdate, updateProgress, checkForUpdates, installUpdate } = updater
  const { reportOpen, setReportOpen, reportFile, setReportFile } = report
  const latest = crashes.data?.[0]
  return (
    <>
      <Group
        title="About Nimbus"
        intro="Nimbus keeps your library and watch history on this device. Extensions bring the catalogs, and you pick what to play. Sync is optional and runs through a server you host yourself. Nimbus is free software under the GPL."
      >
        <Row label="Player">
          <span className="flex items-center gap-2 text-xs text-mist">
            {engine.data && <span aria-hidden="true" className={`h-2 w-2 rounded-full ${engine.data.available ? 'bg-ok' : 'bg-danger'}`} />}
            {engine.data?.detail ?? '…'}
          </span>
        </Row>
        <Row label="Version">
          <span className="text-xs font-medium tabular-nums text-mist">{status.data?.version ?? '…'}</span>
        </Row>
        <Row label="Build">
          <span className="font-mono text-xs text-mist">{__NIMBUS_BUILD__} · {__NIMBUS_CHANNEL__} · {__NIMBUS_COMMIT__}</span>
        </Row>
        {inTauri && (
          <Row label="Updates" help={pendingUpdate ? (install.data?.canSelfUpdate ? `Version ${pendingUpdate.version} is available.` : `Version ${pendingUpdate.version} is available. ${manualUpdateHint(install.data?.kind)}`) : undefined}>
            {pendingUpdate ? (
              install.data?.canSelfUpdate && (
                <button type="button" className={BTN_PRIMARY_SM} onClick={installUpdate} disabled={updateState === 'installing'}>
                  {updateState === 'installing' ? `Installing${updateProgress ? ` ${updateProgress}` : '…'}` : 'Install and restart'}
                </button>
              )
            ) : (
              <button type="button" className={BTN_GLASS_SM} onClick={checkForUpdates} disabled={updateState !== 'idle'}>
                {updateState === 'checking' ? 'Checking…' : 'Check for updates'}
              </button>
            )}
            {updateState !== 'installing' && pendingUpdate && <button type="button" className={BTN_GHOST_SM} onClick={() => setPendingUpdate(null)}>Not now</button>}
          </Row>
        )}
        <Row label="Your data">
          <span className="text-xs text-mist">{status.data ? <Masked value={status.data.dataDir} /> : '…'}</span>
        </Row>
        <Row label="This device">
          <span className="text-xs text-mist">{status.data ? <Masked value={status.data.deviceId} /> : '…'}</span>
        </Row>
        <Row
          label="Crash reports"
          help={
            latest
              ? `${crashes.data!.length} saved, latest ${fmtDate(latest.createdAt)}, ${fmtClock(latest.createdAt)}`
              : 'None so far. Crash reports stay on this device and are never sent anywhere.'
          }
        >
          {latest && (
            <>
              <button
                type="button"
                className={BTN_GLASS_SM}
                onClick={() => navigator.clipboard.writeText(latest.text).then(() => toast('ok', 'Copied. Tokens and addresses are already removed.'), () => toast('error', 'Could not copy'))}
              >
                Copy latest
              </button>
              <button type="button" className={BTN_GHOST_SM} onClick={() => api.clearCrashReports().then(crashes.reload).catch(() => toast('error', 'Could not delete the crash reports'))}>
                Delete all
              </button>
            </>
          )}
        </Row>
        <Row
          label="Diagnostics"
          help={
            reportFile ? (
              <span className="font-mono" title="Saved in the app's data folder">{shortPath(reportFile)}</span>
            ) : (
              'Something not working? This bundles system and graphics info, player stats, extension health and recent logs, with tokens and private addresses removed. You can read it before you save it, and nothing is sent anywhere.'
            )
          }
        >
          <button type="button" className={BTN_GLASS_SM} onClick={() => setReportOpen(true)}>Report a problem…</button>
          {reportFile && inTauri && (
            <>
              <button type="button" className={BTN_GLASS_SM} onClick={() => api.openDiagnosticReport(false).catch((e) => toast('error', isAppError(e) ? e.message : 'Could not open it'))}>Open report</button>
              <button type="button" className={BTN_GHOST_SM} onClick={() => api.openDiagnosticReport(true).catch((e) => toast('error', isAppError(e) ? e.message : 'Could not open the folder'))}>Show folder</button>
            </>
          )}
        </Row>
      </Group>
      {reportOpen && <ReportDialog onClose={() => setReportOpen(false)} onSaved={setReportFile} />}
    </>
  )
}
