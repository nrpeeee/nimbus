import { useToast, type AsyncState } from '../../app/state'
import { ReportDialog } from '../../app/ReportDialog'
import { api, inTauri, isAppError } from '../../services/api'
import { fmtClock, fmtDate } from '../../services/format'
import type { AppStatus, CrashReport, EngineStatus, InstallInfo } from '../../services/types'
import { Masked } from '../../components/Masked'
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
  return (
    <>
      <div className="card set-group">
        <h2>About Nimbus</h2>
        <p className="faint" style={{ margin: '0 0 14px', maxWidth: 560 }}>
          Nimbus keeps your library and watch history on this device. Add-ons bring the catalogs, and you pick what to play. Sync is optional and runs through a server you host yourself. Nimbus is free software under the GPL.
        </p>
        <dl className="kv">
          <dt>Player</dt>
          <dd style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
            {engine.data && <i className={`dot${engine.data.available ? '' : ' off'}`} />}
            {engine.data?.detail ?? '…'}
          </dd>
          <dt>Version</dt><dd>{status.data?.version}</dd>
          <dt>Build</dt><dd>{__NIMBUS_BUILD__} · {__NIMBUS_CHANNEL__} · {__NIMBUS_COMMIT__}</dd>
          {inTauri && (
            <>
              <dt>Updates</dt>
              <dd style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
                {pendingUpdate ? (
                  <>
                    <span>Version {pendingUpdate.version} is available.</span>
                    {install.data?.canSelfUpdate ? (
                      <button className="btn sm primary" onClick={installUpdate} disabled={updateState === 'installing'}>
                        {updateState === 'installing' ? `Installing${updateProgress ? ` ${updateProgress}` : '…'}` : 'Install and restart'}
                      </button>
                    ) : (
                      <span className="muted">{manualUpdateHint(install.data?.kind)}</span>
                    )}
                  </>
                ) : (
                  <button className="btn sm" onClick={checkForUpdates} disabled={updateState !== 'idle'}>
                    {updateState === 'checking' ? 'Checking…' : 'Check for updates'}
                  </button>
                )}
                {updateState !== 'installing' && pendingUpdate && <button className="btn sm ghost" onClick={() => setPendingUpdate(null)}>Not now</button>}
              </dd>
            </>
          )}
          <dt>Your data</dt><dd>{status.data ? <Masked value={status.data.dataDir} /> : '…'}</dd>
          <dt>This device</dt><dd>{status.data ? <Masked value={status.data.deviceId} /> : '…'}</dd>
          <dt>Crash reports</dt>
          <dd style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
            {crashes.data?.length && crashes.data[0] ? (
              <>
                {crashes.data.length} saved, latest {fmtDate(crashes.data[0].createdAt)}, {fmtClock(crashes.data[0].createdAt)}
                <button
                  className="btn sm"
                  onClick={() => navigator.clipboard.writeText(crashes.data![0]!.text).then(() => toast('ok', 'Copied. Tokens and addresses are already removed.'), () => toast('error', 'Could not copy'))}
                >
                  Copy latest
                </button>
                <button className="btn sm ghost" onClick={() => api.clearCrashReports().then(crashes.reload).catch(() => toast('error', 'Could not delete the crash reports'))}>Delete all</button>
              </>
            ) : (
              <span className="faint">None so far. Crash reports stay on this device and are never sent anywhere.</span>
            )}
          </dd>
          <dt>Diagnostics</dt>
          <dd style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
            <button className="btn sm" onClick={() => setReportOpen(true)}>Report a problem…</button>
            {reportFile ? (
              <>
                {inTauri && (
                  <>
                    <button className="btn sm" onClick={() => api.openDiagnosticReport(false).catch((e) => toast('error', isAppError(e) ? e.message : 'Could not open it'))}>Open report</button>
                    <button className="btn sm ghost" onClick={() => api.openDiagnosticReport(true).catch((e) => toast('error', isAppError(e) ? e.message : 'Could not open the folder'))}>Show folder</button>
                  </>
                )}
                <span className="faint path-short" title="Saved in the app's data folder">{shortPath(reportFile)}</span>
              </>
            ) : (
              <span className="faint">Something not working? This bundles system and graphics info, player stats, add-on health and recent logs, with tokens and private addresses removed. You can read it before you save it, and nothing is sent anywhere.</span>
            )}
            {reportOpen && <ReportDialog onClose={() => setReportOpen(false)} onSaved={setReportFile} />}
          </dd>

        </dl>
      </div>
    </>
  )
}
