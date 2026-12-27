// Settings → Sync: connect to your sync server, sign in (browser or a code),
// see this account's devices, sign out or delete the cloud copy.
import { useEffect, useState } from 'react'
import { api, inTauri, isAppError } from '../../services/api'
import { MIN_VAULT_PASSPHRASE_CHARS, vaultPassphraseTooShort } from '../../services/types'
import type { LoginView, SyncDevice, SyncStatus, VaultStatusView } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { AlertTriangle, Check, Copy, ExternalLink, KeyRound, Lock, RefreshCw, ShieldCheck, Trash2, Unlock } from 'lucide-react'
import { ErrorNotice, Spinner } from '../../components/ui'
import { Switch, TextField } from '../../components/controls'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM } from '../../components/glass'
import { BTN_DANGER_GLASS_SM, BTN_DANGER_SM, Group, Row, TAG_ACCENT } from './rows'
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
    <svg className="flex-none rounded-lg" width={size} height={size} viewBox={`0 0 ${n} ${n}`} shapeRendering="crispEdges" role="img" aria-label="QR code">
      <rect width={n} height={n} fill="#fff" />
      <path d={path} fill="#070B16" />
    </svg>
  )
}

const LINK = 'font-medium text-accent-soft underline-offset-2 hover:underline nimbus-focus rounded'

// The app's web view doesn't open new windows, so the links ask the shell to open the browser.
function LoginPanel({ login, openPage, onCancel }: { login: LoginView; openPage: () => void; onCancel: () => void }) {
  if (login.kind === 'browser') {
    return (
      <div className="flex flex-wrap items-center gap-4 p-4">
        <Spinner small />
        <div className="min-w-0 flex-1">
          <h3 className="text-sm font-medium text-pearl">Finish signing in in your browser</h3>
          <p className="mt-0.5 text-xs leading-relaxed text-muted">
            Your identity provider opened in the browser. Nimbus is waiting for it on this computer.{' '}
            <button type="button" className={LINK} onClick={openPage}>Open it again</button>
          </p>
        </div>
        <button type="button" className={BTN_GHOST_SM} onClick={onCancel}>Cancel</button>
      </div>
    )
  }
  return (
    <div className="flex flex-wrap items-start gap-4 p-4">
      <QrCode rows={login.qr} />
      <div className="min-w-0 flex-1">
        <h3 className="text-sm font-medium text-pearl">Sign in on your phone</h3>
        <p className="mt-0.5 text-xs leading-relaxed text-muted">Scan the code, or open <span className="font-mono text-mist">{login.verificationUri}</span> and enter:</p>
        <div className="my-3 inline-block rounded-lg px-4 py-2 font-mono text-2xl font-medium tracking-[0.25em] text-pearl nimbus-glass">{login.userCode}</div>
        <p className="text-xs text-muted">
          The code works until {fmtClock(login.expiresAt)}. <button type="button" className={LINK} onClick={openPage}>Open here instead</button>
        </p>
      </div>
      <button type="button" className={BTN_GHOST_SM} onClick={onCancel}>Cancel</button>
    </div>
  )
}

function ErrorLine({ text }: { text: string }) {
  return (
    <p role="alert" className="mt-2 flex items-start gap-1.5 text-xs text-danger">
      <AlertTriangle className="mt-px h-3.5 w-3.5 flex-none" aria-hidden="true" /> {text}
    </p>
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
    <Row top label="Devices" help="Everything signed in to this account. Removing one signs it out; its own library stays on it.">
      <div className="w-full sm:w-80">
        {devices.loading && !devices.data && <Spinner small />}
        {active.length > 0 && (
          <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-lg border border-white/[0.08]">
            {active.map((d) => (
              <li key={d.id} className="flex items-center justify-between gap-3 px-3 py-2">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2 text-sm font-medium text-pearl">
                    {d.name} {d.current && <span className={TAG_ACCENT}>This device</span>}
                  </div>
                  <div className="text-xs text-muted">{d.platform} · seen {ago(d.lastSeenAt)}</div>
                </div>
                {confirm === d.id ? (
                  <button type="button" className={BTN_DANGER_SM} onClick={() => revoke(d)} onBlur={() => setConfirm(null)} autoFocus>Sign out?</button>
                ) : (
                  <button
                    type="button"
                    onClick={() => revoke(d)}
                    aria-label={`Remove ${d.name}`}
                    title="Sign out this device"
                    className="flex h-8 w-8 flex-none cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.08] hover:text-danger nimbus-focus"
                  >
                    <Trash2 className="h-4 w-4" aria-hidden="true" />
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
      </div>
    </Row>
  )
}

function ExtensionVaultSection() {
  const toast = useToast()
  const vs = useAsync(() => api.vaultStatus(), [])
  useAppEvents((e) => e.kind === 'syncChanged' && vs.reload())
  const [passphrase, setPassphrase] = useState('')
  const [busy, setBusy] = useState(false)
  const [showSetup, setShowSetup] = useState(false)

  const v: VaultStatusView | null = vs.data
  if (!v) return null

  const runVault = async (f: () => Promise<VaultStatusView>, okText?: string) => {
    setBusy(true)
    try {
      const next = await f()
      vs.setData(next)
      setPassphrase('')
      setShowSetup(false)
      if (okText) toast('ok', okText)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Vault action failed')
    } finally {
      setBusy(false)
    }
  }

  const generateKey = async () => {
    try {
      const key = await api.vaultGeneratePairingKey()
      setPassphrase(key)
      setShowSetup(true)
      toast('ok', 'Generated a 6-word pairing key. Copy and save it before enabling.')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not generate pairing key')
    }
  }

  const copyKey = async () => {
    if (!passphrase.trim()) return
    try {
      await navigator.clipboard.writeText(passphrase.trim())
      toast('ok', 'Pairing key copied')
    } catch {
      toast('error', 'Could not copy to clipboard')
    }
  }

  // With no vault yet, the passphrase makes one.
  const tooShort = vaultPassphraseTooShort(!v.hasRemote, passphrase)

  const approveLocalHost = async (host: string) => {
    setBusy(true)
    try {
      await api.approveHost(host)
      const next = await api.vaultSyncNow()
      vs.setData(next)
      toast('ok', `Approved ${host}`)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : `Could not approve ${host}`)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <Row
        top
        label="Encrypted extension sync"
        help="Client-side AES-256-GCM encrypted vault (PBKDF2 210,000 SHA-256 rounds). Your sync server only stores opaque ciphertext; your key stays in the OS credential store."
      >
        <div className="w-full space-y-3 sm:w-96">
          <div className="flex items-center justify-between gap-3">
            <span className="flex items-center gap-2 text-xs text-mist">
              {v.enabled && v.unlocked ? (
                <>
                  <Lock className="h-3.5 w-3.5 text-ok" aria-hidden="true" /> Enabled &amp; unlocked
                </>
              ) : v.hasRemote && !v.unlocked ? (
                <>
                  <KeyRound className="h-3.5 w-3.5 text-warn" aria-hidden="true" /> Vault found — unlock to restore
                </>
              ) : (
                'Off on this device'
              )}
            </span>
            <Switch
              checked={v.enabled && v.unlocked}
              disabled={busy}
              label="Encrypted extension sync"
              onChange={(checked) => {
                if (!checked) {
                  void runVault(() => api.vaultDisable(), 'Encrypted extension sync turned off')
                } else {
                  setShowSetup(true)
                }
              }}
            />
          </div>

          {v.enabled && v.unlocked && (
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                className={BTN_GLASS_SM}
                disabled={busy}
                onClick={() => runVault(() => api.vaultSyncNow(), 'Extension vault encrypted and queued')}
              >
                <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Update vault
              </button>
              <button
                type="button"
                className={BTN_GHOST_SM}
                disabled={busy}
                onClick={() => runVault(() => api.vaultDisable(), 'Vault key cleared from this device')}
              >
                Lock &amp; disable
              </button>
            </div>
          )}

          {(showSetup || (v.hasRemote && !v.unlocked)) && (
            <form
              className="space-y-2 rounded-lg border border-white/[0.08] bg-white/[0.03] p-3"
              onSubmit={(e) => {
                e.preventDefault()
                if (!passphrase.trim() || tooShort) return
                const action = v.hasRemote && !v.unlocked ? () => api.vaultUnlock(passphrase) : () => api.vaultEnable(passphrase)
                void runVault(action, v.hasRemote ? 'Vault unlocked and extensions restored' : 'Encrypted extension vault enabled')
              }}
            >
              <TextField
                value={passphrase}
                onChange={(e) => setPassphrase(e.target.value)}
                placeholder={v.hasRemote ? 'Enter passphrase or 6-word pairing key' : `New passphrase (at least ${MIN_VAULT_PASSPHRASE_CHARS} characters)`}
                aria-label="Vault passphrase or pairing key"
                spellCheck={false}
                className="w-full font-mono text-xs"
              />
              <div className="flex flex-wrap items-center gap-2">
                <button type="submit" className={BTN_PRIMARY_SM} disabled={busy || !passphrase.trim() || tooShort}>
                  {v.hasRemote && !v.unlocked ? <Unlock className="h-3.5 w-3.5" aria-hidden="true" /> : <Lock className="h-3.5 w-3.5" aria-hidden="true" />}
                  {v.hasRemote && !v.unlocked ? 'Unlock vault' : 'Enable vault'}
                </button>
                {!(v.hasRemote && !v.unlocked) && (
                  <button type="button" className={BTN_GLASS_SM} disabled={busy} onClick={generateKey}>
                    <KeyRound className="h-3.5 w-3.5" aria-hidden="true" /> Generate 6-word key
                  </button>
                )}
                {passphrase.trim() && (
                  <button type="button" className={BTN_GHOST_SM} onClick={copyKey}>
                    <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy
                  </button>
                )}
                {showSetup && (
                  <button type="button" className={BTN_GHOST_SM} onClick={() => setShowSetup(false)}>
                    Cancel
                  </button>
                )}
              </div>
            </form>
          )}

          {v.pendingLocalHosts.length > 0 && (
            <div className="space-y-2 rounded-lg border border-warn/30 bg-warn/10 p-3 text-xs text-mist">
              <p className="font-medium text-warn">Local network extensions need approval on this device</p>
              <ul className="space-y-1.5">
                {v.pendingLocalHosts.map((host) => (
                  <li key={host} className="flex items-center justify-between gap-2">
                    <span className="truncate font-mono text-pearl">{host}</span>
                    <button type="button" className={BTN_GLASS_SM} disabled={busy} onClick={() => approveLocalHost(host)}>
                      <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" /> Allow
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          )}

          {v.lastError && <ErrorLine text={v.lastError} />}
        </div>
      </Row>
    </>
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
    let answered = false
    try {
      const r = await f()
      if (r && typeof r === 'object' && 'phase' in r) {
        st.setData(r as SyncStatus)
        answered = true
      }
      if (okText) toast('ok', okText)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Something went wrong')
    } finally {
      setBusy(false)
      if (!answered) st.reload()
    }
  }

  const signIn = (method: 'browser' | 'device') =>
    run(async () => {
      const view = await api.syncSignIn(method)
      // In the app, the core opens the system browser; in dev, the page does.
      if (view.kind === 'browser' && !inTauri) window.open(view.url, '_blank', 'noopener')
    })

  if (!s)
    return (
      <Group title="Sync" id="sync">
        <div className="p-4">{st.error ? <ErrorNotice error={st.error} onRetry={st.reload} /> : <Spinner small />}</div>
      </Group>
    )

  const state = s.signedIn ? (
    <span
      className={`inline-flex items-center gap-1.5 rounded-md border px-2 py-0.5 text-[11px] font-medium ${
        s.phase === 'error' ? 'border-warn/40 bg-warn/10 text-warn' : s.phase === 'syncing' ? 'border-accent/40 bg-accent/15 text-accent-soft' : 'border-ok/40 bg-ok/10 text-ok'
      }`}
    >
      {s.phase === 'syncing' ? <><Spinner small /> Syncing</> : s.phase === 'error' ? <><AlertTriangle className="h-3 w-3" aria-hidden="true" /> Retrying</> : <><Check className="h-3 w-3" aria-hidden="true" /> Up to date</>}
    </span>
  ) : undefined

  return (
    <Group title="Sync" id="sync" extra={state}>
      {!s.available ? (
        <Row label="Sync isn't available in this build." />
      ) : !s.signedIn ? (
        <>
          <Row
            label="Sync server"
            help={<>Your own Nimbus sync server, e.g. <span className="font-mono text-mist">https://sync.example.com</span>. Favorites, progress and settings sync through it; extensions, stream links and network approvals never leave this device.</>}
          >
            <form className="flex items-center gap-2" onSubmit={(e) => (e.preventDefault(), server.trim() && run(() => api.syncSetServer(server.trim()), 'Sync server found'))}>
              <TextField value={server} onChange={(e) => setServer(e.target.value)} placeholder="https://sync.example.com" aria-label="Sync server address" className="w-60" />
              <button className={BTN_GLASS_SM} disabled={busy || !server.trim() || server.trim() === s.serverUrl}>Connect</button>
            </form>
          </Row>
          {s.serverUrl && !s.login && (
            <Row label="Account" help="Sign in with the identity provider your server uses. Your library on this computer is merged into the account.">
              {s.supportsBrowser && (
                <button type="button" className={BTN_PRIMARY_SM} disabled={busy} onClick={() => signIn('browser')}>
                  <ExternalLink className="h-4 w-4" aria-hidden="true" /> Sign in
                </button>
              )}
              {s.supportsDevice && <button type="button" className={BTN_GLASS_SM} disabled={busy} onClick={() => signIn('device')}>Sign in with a code</button>}
            </Row>
          )}
          {s.login && <LoginPanel login={s.login} openPage={() => run(() => api.syncOpenLoginPage())} onCancel={() => run(() => api.syncCancelSignIn())} />}
          {s.lastError && <div className="px-4 pb-3"><ErrorLine text={s.lastError} /></div>}
        </>
      ) : (
        <>
          <Row
            label={s.accountName ?? 'Signed in'}
            help={
              <>
                <span className="font-mono text-mist">{s.serverUrl}</span> · last synced {ago(s.lastSyncAt)}
                {s.pending > 0 && <> · {s.pending} change{s.pending === 1 ? '' : 's'} waiting</>}
                {s.lastError && <ErrorLine text={s.lastError} />}
              </>
            }
          >
            <button type="button" className={BTN_GLASS_SM} disabled={busy || s.phase === 'syncing'} onClick={() => run(() => api.syncNow())}>
              <RefreshCw className="h-4 w-4" aria-hidden="true" /> Sync now
            </button>
            <button type="button" className={BTN_GHOST_SM} disabled={busy} onClick={() => run(() => api.syncSignOut(), 'Signed out of sync')}>Sign out</button>
          </Row>
          <Devices signedIn={s.signedIn} />
          <ExtensionVaultSection />
          <Row label="Delete cloud data" help="Removes everything stored on the sync server for this account and signs every device out. Each device keeps its own library.">
            {armDelete ? (
              <>
                <button type="button" className={BTN_DANGER_SM} disabled={busy} onClick={() => (setArmDelete(false), run(() => api.syncDeleteCloudData(), 'Cloud data deleted'))}>
                  <Trash2 className="h-4 w-4" aria-hidden="true" /> Yes, delete it
                </button>
                <button type="button" className={BTN_GHOST_SM} onClick={() => setArmDelete(false)}>Keep it</button>
              </>
            ) : (
              <button type="button" className={BTN_DANGER_GLASS_SM} disabled={busy} onClick={() => setArmDelete(true)}>
                <Trash2 className="h-4 w-4" aria-hidden="true" /> Delete…
              </button>
            )}
          </Row>
        </>
      )}
    </Group>
  )
}
