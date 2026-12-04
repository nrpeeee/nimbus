// Settings → Sync: connect to your sync server, sign in (browser or a code),
// see this account's devices, sign out or delete the cloud copy.
import { useEffect, useState } from 'react'
import { api, inTauri, isAppError } from '../../services/api'
import type { LoginView, SyncDevice, SyncStatus } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { fmtClock, fmtDate } from '../../services/format'

function ago(iso?: string | null): string {
  if (!iso) return 'never'
  const s = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000)
  if (s < 45) return 'just now'
  if (s < 90 * 60) return `${Math.round(s / 60)} min ago`
  if (s < 36 * 3600) return `${Math.round(s / 3600)} h ago`
  return fmtDate(iso)
}

/** QR code from the core's module rows, with a 4-module quiet zone. */
function QrCode({ rows, size = 168 }: { rows: string[]; size?: number }) {
  if (!rows.length) return null
  const n = rows.length + 8
  const path = rows
    .flatMap((r, y) => [...r].map((c, x) => (c === '1' ? `M${x + 4} ${y + 4}h1v1h-1z` : '')))
    .join('')
  return (
    <svg className="qr" width={size} height={size} viewBox={`0 0 ${n} ${n}`} shapeRendering="crispEdges" role="img" aria-label="QR code">
      <rect width={n} height={n} fill="#fff" />
      <path d={path} fill="#070B16" />
    </svg>
  )
}

function LoginPanel({ login, onCancel, onOpen }: { login: LoginView; onCancel: () => void; onOpen: () => void }) {
  if (login.kind === 'browser') {
    return (
      <div className="sync-login">
        <Spinner small />
        <div>
          <div className="label">Finish signing in in your browser</div>
          <div className="help">
            Your identity provider opened in the browser. Nimbus is waiting for it on this computer.{' '}
            <button type="button" className="link" onClick={onOpen}>Open it again</button>
          </div>
        </div>
        <button className="btn ghost sm" onClick={onCancel}>Cancel</button>
      </div>
    )
  }
  return (
    <div className="sync-login device">
      <QrCode rows={login.qr} />
      <div>
        <div className="label">Sign in on your phone</div>
        <div className="help">Scan the code, or open <span className="mono">{login.verificationUri}</span> and enter:</div>
        <div className="user-code">{login.userCode}</div>
        <div className="help">The code works until {fmtClock(login.expiresAt)}. <button type="button" className="link" onClick={onOpen}>Open here instead</button></div>
      </div>
      <button className="btn ghost sm" onClick={onCancel}>Cancel</button>
    </div>
  )
}

function Devices({ signedIn }: { signedIn: boolean }) {
  const toast = useToast()
  // Before the early return below: a hook that is sometimes skipped breaks React when signedIn changes.
  const [confirm, setConfirm] = useState<string | null>(null)
  const devices = useAsync(() => (signedIn ? api.syncDevices() : Promise.resolve([] as SyncDevice[])), [signedIn])
  useAppEvents((e) => e.kind === 'syncChanged' && signedIn && devices.reload())
  if (!signedIn) return null
  const revoke = async (d: SyncDevice) => {
    // Two clicks: the first arms the button.
    if (confirm !== d.id) return setConfirm(d.id)
    setConfirm(null)
    try {
      await api.syncRevokeDevice(d.id)
      toast('ok', `${d.name} signed out`)
      devices.reload()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not remove the device')
    }
  }
  const active = (devices.data ?? []).filter((d) => !d.revokedAt)
  return (
    <div className="set-row" style={{ alignItems: 'flex-start' }}>
      <div>
        <div className="label">Devices</div>
        <div className="help">Everything signed in to this account. Removing one signs it out; its own library stays on it.</div>
      </div>
      <div className="device-list">
        {devices.loading && !devices.data && <Spinner small />}
        {active.map((d) => (
          <div key={d.id} className="device">
            <div>
              <div className="name">
                {d.name} {d.current && <span className="chip accent">This device</span>}
              </div>
              <div className="faint">{d.platform} · seen {ago(d.lastSeenAt)}</div>
            </div>
            {confirm === d.id ? (
              <button className="btn danger sm" onClick={() => revoke(d)} onBlur={() => setConfirm(null)} autoFocus>Sign out?</button>
            ) : (
              <button className="icon-btn" onClick={() => revoke(d)} aria-label={`Remove ${d.name}`} title="Sign out this device"><Icon.Trash /></button>
            )}
          </div>
        ))}
      </div>
    </div>
  )
}

export function SyncSection() {
  const toast = useToast()
  const st = useAsync(() => api.syncStatus(), [])
  const [server, setServer] = useState('')
  const [busy, setBusy] = useState(false)
  const [armDelete, setArmDelete] = useState(false)
  useAppEvents((e) => e.kind === 'syncChanged' && st.reload())
  const s: SyncStatus | null = st.data
  useEffect(() => {
    // The address of the server in use, also when it is changed or cleared elsewhere (another window, a sync event).
    setServer(s?.serverUrl ?? '')
  }, [s?.serverUrl])

  const run = async (f: () => Promise<unknown>, okText?: string) => {
    setBusy(true)
    try {
      const r = await f()
      if (r && typeof r === 'object' && 'phase' in r) st.setData(r as SyncStatus)
      if (okText) toast('ok', okText)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Something went wrong')
    } finally {
      setBusy(false)
      st.reload()
    }
  }

  const signIn = (method: 'browser' | 'device') =>
    run(async () => {
      const view = await api.syncSignIn(method)
      // In the app, the core opens the system browser; in dev, the page does.
      if (view.kind === 'browser' && !inTauri) window.open(view.url, '_blank', 'noopener')
    })

  if (!s) return <div className="card set-group"><h2>Sync</h2><Spinner small /></div>

  return (
    <div className="card set-group" id="sync">
      <h2>
        Sync
        {s.signedIn && (
          <span className={`sync-state ${s.phase}`}>
            {s.phase === 'syncing' ? <><Spinner small /> Syncing</> : s.phase === 'error' ? <><Icon.Alert width={14} /> Retrying</> : <><Icon.Check width={14} /> Up to date</>}
          </span>
        )}
      </h2>
      {!s.available ? (
        <p className="help">Sync isn't available in this build.</p>
      ) : !s.signedIn ? (
        <>
          <div className="set-row">
            <div>
              <div className="label">Sync server</div>
              <div className="help">Your own Nimbus sync server, e.g. <span className="mono">https://sync.example.com</span>. Favorites, progress and settings sync through it; add-ons, stream links and network approvals never leave this device.</div>
            </div>
            <form className="ctl" onSubmit={(e) => (e.preventDefault(), server.trim() && run(() => api.syncSetServer(server.trim()), 'Sync server found'))}>
              <input className="input" value={server} onChange={(e) => setServer(e.target.value)} placeholder="https://sync.example.com" style={{ width: 260 }} aria-label="Sync server address" />
              <button className="btn" disabled={busy || !server.trim() || server.trim() === s.serverUrl}>Connect</button>
            </form>
          </div>
          {s.serverUrl && !s.login && (
            <div className="set-row">
              <div>
                <div className="label">Account</div>
                <div className="help">Sign in with the identity provider your server uses. Your library on this computer is merged into the account.</div>
              </div>
              <div className="ctl">
                {s.supportsBrowser && <button className="btn primary" disabled={busy} onClick={() => signIn('browser')}><Icon.External /> Sign in</button>}
                {s.supportsDevice && <button className="btn" disabled={busy} onClick={() => signIn('device')}>Sign in with a code</button>}
              </div>
            </div>
          )}
          {s.login && <LoginPanel login={s.login} onCancel={() => run(() => api.syncCancelSignIn())} onOpen={() => run(async () => {
            if (inTauri) return api.syncOpenLoginPage()
            // In dev there is no shell to ask: the page opens it.
            const l = s.login!
            window.open(l.kind === 'browser' ? l.url : (l.verificationUriComplete ?? l.verificationUri), '_blank', 'noopener')
          })} />}
          {s.lastError && <p className="sync-error"><Icon.Alert width={15} /> {s.lastError}</p>}
        </>
      ) : (
        <>
          <div className="set-row">
            <div>
              <div className="label">{s.accountName ?? 'Signed in'}</div>
              <div className="help">
                <span className="mono">{s.serverUrl}</span> · last synced {ago(s.lastSyncAt)}
                {s.pending > 0 && <> · {s.pending} change{s.pending === 1 ? '' : 's'} waiting</>}
              </div>
              {s.lastError && <p className="sync-error"><Icon.Alert width={15} /> {s.lastError}</p>}
            </div>
            <div className="ctl">
              <button className="btn" disabled={busy || s.phase === 'syncing'} onClick={() => run(() => api.syncNow())}><Icon.Refresh /> Sync now</button>
              <button className="btn ghost" disabled={busy} onClick={() => run(() => api.syncSignOut(), 'Signed out of sync')}>Sign out</button>
            </div>
          </div>
          <Devices signedIn={s.signedIn} />
          <div className="set-row">
            <div>
              <div className="label">Delete cloud data</div>
              <div className="help">Removes everything stored on the sync server for this account and signs every device out. Each device keeps its own library.</div>
            </div>
            <div className="ctl">
              {armDelete ? (
                <>
                  <button className="btn danger" disabled={busy} onClick={() => (setArmDelete(false), run(() => api.syncDeleteCloudData(), 'Cloud data deleted'))}>
                    <Icon.Trash /> Yes, delete it
                  </button>
                  <button className="btn ghost" onClick={() => setArmDelete(false)}>Keep it</button>
                </>
              ) : (
                <button className="btn danger" disabled={busy} onClick={() => setArmDelete(true)}><Icon.Trash /> Delete…</button>
              )}
            </div>
          </div>
        </>
      )}
    </div>
  )
}
