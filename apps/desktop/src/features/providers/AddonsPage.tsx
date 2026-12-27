import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { AlertTriangle, ArrowDown, ArrowUp, Clock, Code2, Copy, House, KeyRound, Lock, LockOpen, Plus, RefreshCw, Search, Server, ShieldCheck, Trash2, Unlock } from 'lucide-react'
import { MaskedUrl } from '../../components/Masked'
import { api, isAppError } from '../../services/api'
import { MIN_VAULT_PASSPHRASE_CHARS, vaultPassphraseTooShort } from '../../services/types'
import { artUrl } from '../../services/artwork'
import type { AppError, BackupEntry, JellyfinCredentials, ProviderHealth, ProviderInfo, ProviderManifest, ProviderPreview, ProviderTrust, VaultStatusView } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { useKiosk } from '../../app/kiosk'
import { ErrorNotice, Notice, Spinner } from '../../components/ui'
import { PinLockGate } from '../../components/PinLockGate'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM, PAGE_SUB, PAGE_TITLE, TAG, TAG_ACCENT, TAG_DANGER, TAG_OK, TAG_WARN } from '../../components/glass'
import { Segmented, Switch, TextField } from '../../components/controls'
import { CINEMETA_URL } from '../home/HomePage'
import { hostOf, typeLabel } from '../../services/format'
import { BTN_DANGER_SM } from '../settings/rows'

const RES_LABEL: Record<string, string> = { catalog: 'Catalogs', meta: 'Details', stream: 'Streams', subtitles: 'Subtitles' }

const ICON_BTN =
  'flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl disabled:cursor-not-allowed disabled:opacity-35 nimbus-focus'
const CARD_TITLE = 'text-sm font-medium text-pearl'

function Logo({ m, off }: { m: ProviderManifest; off?: boolean }) {
  // The address that failed, so a different logo (a refreshed manifest, another add-on previewed) gets its chance.
  const [brokenSrc, setBrokenSrc] = useState<string | null>(null)
  return (
    <div className={`flex h-9 w-9 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-white/[0.06] text-sm font-medium text-mist ${off ? 'opacity-45 grayscale' : ''}`}>
      {m.logo && brokenSrc !== m.logo ? (
        <img src={artUrl(m.logo)} alt="" referrerPolicy="no-referrer" className="h-full w-full object-contain p-1.5" onError={() => setBrokenSrc(m.logo ?? null)} />
      ) : (
        m.name.slice(0, 1).toUpperCase()
      )}
    </div>
  )
}

function Capabilities({ m }: { m: ProviderManifest }) {
  const resources = [...new Set(m.resources.map((r) => r.resource))]
  const sourcesOnly = resources.includes('stream') && m.catalogs.length === 0
  return (
    <>
      <div className="flex flex-wrap gap-1.5">
        <span className={TAG}>{m.protocol === 'stremio' ? 'Stremio add-on' : m.protocol === 'jellyfin' ? 'Jellyfin server' : 'Nimbus provider'}</span>
        {resources.map((r) => (
          <span key={r} className={TAG}>{RES_LABEL[r] ?? r}</span>
        ))}
        {m.types.length > 0 && <span className={TAG}>{m.types.map((t) => typeLabel(t, true)).join(' · ')}</span>}
        {m.catalogs.length > 0 && <span className={TAG}>{m.catalogs.length} catalog{m.catalogs.length > 1 ? 's' : ''}</span>}
        {m.expiringUrls && (
          <span className={TAG}>
            <Clock className="h-3 w-3" aria-hidden="true" />
            Expiring links
          </span>
        )}
        {m.requiresAuth && (
          <span className={TAG_WARN}>
            <AlertTriangle className="h-3 w-3" aria-hidden="true" />
            Needs configuration
          </span>
        )}
      </div>
      {sourcesOnly && <p className="mt-2 text-xs text-muted">Streams only: it won't add rows to Home or Discover. Open a title to see its streams.</p>}
    </>
  )
}

const TRUST: Record<ProviderTrust, { label: string; help: string; className: string; icon: typeof Lock }> = {
  personal: { label: 'Personal server', help: 'Your own media server (direct play). Its API token is stored only in your OS credential store.', className: TAG_ACCENT, icon: Server },
  local: { label: 'Local network', help: 'Runs on this computer or your own network, at an address you allowed.', className: TAG, icon: House },
  encrypted: { label: 'Encrypted', help: "Reached over HTTPS, so nobody in between can read or change what it sends. This doesn't vouch for who runs it.", className: TAG_OK, icon: Lock },
  unencrypted: { label: 'Not encrypted', help: 'Reached over plain HTTP: anyone on the way can see your requests and change the answers.', className: TAG_WARN, icon: LockOpen },
}

/** How the extension is reached. Who runs it is something Nimbus can't know, so this doesn't suggest otherwise. */
function Trust({ trust }: { trust: ProviderTrust }) {
  const t = TRUST[trust]
  return (
    <span className={t.className} title={t.help}>
      <t.icon className="h-3 w-3" aria-hidden="true" />
      {t.label}
      <span className="sr-only">. {t.help}</span>
    </span>
  )
}

function Panel({ title, action, children, label }: { title: string; action?: ReactNode; children: ReactNode; label?: string }) {
  return (
    <section aria-label={label ?? title} className="space-y-3 rounded-xl p-4 nimbus-glass">
      <div className="flex items-center justify-between gap-2">
        <h2 className={CARD_TITLE}>{title}</h2>
        {action}
      </div>
      {children}
    </section>
  )
}

/** Asked before a sign-in goes over the internet unencrypted. Nothing has been sent yet. */
export function UnencryptedNotice({ message, busy, onContinue, onCancel }: { message: string; busy: boolean; onContinue: () => void; onCancel: () => void }) {
  return (
    <Notice
      kind="warn"
      title="Send your sign-in unencrypted?"
      actions={
        <>
          <button type="button" className={BTN_PRIMARY_SM} onClick={onCancel}>
            Don't send
          </button>
          <button type="button" className={BTN_GLASS_SM} onClick={onContinue} disabled={busy}>
            <LockOpen className="h-4 w-4" aria-hidden="true" /> Send anyway
          </button>
        </>
      }
    >
      {message} Nothing has been sent yet.
    </Notice>
  )
}

/** Connect a personal Jellyfin server via API key or username/password sign-in. */
function JellyfinConnector({ onInstalled, initialUrl = '' }: { onInstalled: () => void; initialUrl?: string }) {
  const toast = useToast()
  const [serverUrl, setServerUrl] = useState(initialUrl)
  const [authMode, setAuthMode] = useState<'apiKey' | 'signIn'>('apiKey')
  const [apiKey, setApiKey] = useState('')
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState<'test' | 'connect' | 'approve' | null>(null)
  const [preview, setPreview] = useState<ProviderPreview | null>(null)
  const [error, setError] = useState<AppError | null>(null)
  const [pendingAction, setPendingAction] = useState<'test' | 'connect'>('test')

  // The address the user agreed to use without encryption. Another address is asked about again.
  const unencryptedOk = useRef<string | null>(null)

  const buildCredentials = (): JellyfinCredentials => ({
    serverUrl: serverUrl.trim(),
    apiKey: authMode === 'apiKey' ? apiKey.trim() : null,
    username: authMode === 'signIn' ? username.trim() : null,
    password: authMode === 'signIn' ? password : null,
    allowUnencrypted: unencryptedOk.current === serverUrl.trim(),
  })

  const canSubmit =
    serverUrl.trim().length > 0 &&
    (authMode === 'apiKey' ? apiKey.trim().length > 0 : username.trim().length > 0)

  const runTest = async () => {
    setBusy('test')
    setPendingAction('test')
    setError(null)
    setPreview(null)
    try {
      const found = await api.testJellyfin(buildCredentials())
      setPreview(found)
    } catch (e) {
      setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      setBusy(null)
    }
  }

  const runConnect = async () => {
    setBusy('connect')
    setPendingAction('connect')
    setError(null)
    try {
      const info = await api.addJellyfin(buildCredentials())
      toast('ok', `${info.manifest.name} connected`)
      setPreview(null)
      setApiKey('')
      setPassword('')
      setUsername('')
      setServerUrl('')
      onInstalled()
    } catch (e) {
      setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      setBusy(null)
    }
  }

  const sendUnencrypted = () => {
    unencryptedOk.current = serverUrl.trim()
    void (pendingAction === 'connect' ? runConnect() : runTest())
  }

  const approve = async () => {
    const host = error?.host || hostOf(serverUrl)
    if (!host) return
    setBusy('approve')
    try {
      await api.approveHost(host)
      toast('ok', `Allowed ${host}`)
      if (pendingAction === 'connect') await runConnect()
      else await runTest()
    } catch (e) {
      setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
      setBusy(null)
    }
  }

  return (
    <div className="space-y-3">
      <p className="text-xs leading-relaxed text-muted">
        Connect your personal Jellyfin server for direct-play streams and unified IMDb/TMDB search. Your API token is stored only in your OS credential store, never in SQLite or sync.
      </p>
      <Segmented
        label="Jellyfin sign-in method"
        value={authMode}
        onChange={(v) => {
          setAuthMode(v)
          setError(null)
          setPreview(null)
        }}
        options={[
          ['apiKey', 'API key'],
          ['signIn', 'Sign in'],
        ]}
      />
      <form
        className="space-y-2.5"
        onSubmit={(e) => {
          e.preventDefault()
          if (canSubmit && busy === null) void runTest()
        }}
      >
        <TextField
          value={serverUrl}
          onChange={(e) => {
            setServerUrl(e.target.value)
            setError(null)
            setPreview(null)
          }}
          placeholder="http://192.168.1.50:8096"
          aria-label="Jellyfin server URL"
          spellCheck={false}
          className="w-full font-mono text-xs"
        />
        {authMode === 'apiKey' ? (
          <TextField
            type="password"
            autoFocus={initialUrl !== ''}
            value={apiKey}
            onChange={(e) => {
              setApiKey(e.target.value)
              setError(null)
            }}
            placeholder="Jellyfin API key"
            aria-label="Jellyfin API key"
            spellCheck={false}
            autoComplete="off"
            className="w-full font-mono text-xs"
          />
        ) : (
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <TextField
              value={username}
              onChange={(e) => {
                setUsername(e.target.value)
                setError(null)
              }}
              placeholder="Username"
              aria-label="Jellyfin username"
              spellCheck={false}
              autoComplete="username"
              className="w-full text-xs"
            />
            <TextField
              type="password"
              value={password}
              onChange={(e) => {
                setPassword(e.target.value)
                setError(null)
              }}
              placeholder="Password"
              aria-label="Jellyfin password"
              autoComplete="current-password"
              className="w-full text-xs"
            />
          </div>
        )}
        <div className="flex flex-wrap gap-2 pt-0.5">
          <button type="submit" className={BTN_GLASS_SM} disabled={!canSubmit || busy !== null}>
            {busy === 'test' ? <Spinner small /> : <Search className="h-4 w-4" aria-hidden="true" />}
            Test connection
          </button>
          <button type="button" className={`${BTN_PRIMARY_SM} flex-1`} onClick={() => void runConnect()} disabled={!canSubmit || busy !== null}>
            {busy === 'connect' ? <Spinner small /> : <Server className="h-4 w-4" aria-hidden="true" />}
            Connect server
          </button>
        </div>
      </form>
      {error?.code === 'localNeedsApproval' ? (
        <Notice
          kind="warn"
          title="This Jellyfin server is on your local network"
          actions={
            <>
              <button type="button" className={BTN_PRIMARY_SM} onClick={() => void approve()} disabled={busy !== null}>
                <ShieldCheck className="h-4 w-4" aria-hidden="true" /> Allow {error.host || hostOf(serverUrl)}
              </button>
              <button type="button" className={BTN_GLASS_SM} onClick={() => setError(null)}>
                Cancel
              </button>
            </>
          }
        >
          Nimbus blocks local and private addresses by default until you approve them on this device. Allow this address to connect to your Jellyfin server.
        </Notice>
      ) : error?.code === 'notEncrypted' ? (
        <UnencryptedNotice message={error.message} busy={busy !== null} onContinue={sendUnencrypted} onCancel={() => setError(null)} />
      ) : error ? (
        <ErrorNotice error={error} />
      ) : null}
      {preview && (
        <div className="space-y-2.5 rounded-lg border border-white/15 bg-white/[0.04] p-3" role="region" aria-label={`Preview of ${preview.manifest.name}`}>
          <div className="flex items-start gap-3">
            <Logo m={preview.manifest} />
            <div className="min-w-0">
              <p className="text-sm font-medium text-pearl">
                {preview.manifest.name} <span className="text-xs font-normal tabular-nums text-muted">v{preview.manifest.version}</span>
              </p>
              <p className="truncate font-mono text-xs text-muted">{preview.manifest.id}</p>
            </div>
          </div>
          <Capabilities m={preview.manifest} />
          <Trust trust={preview.trust} />
          <div className="flex gap-2 pt-1">
            <button type="button" className={BTN_PRIMARY_SM} onClick={() => void runConnect()} disabled={busy !== null}>
              {busy === 'connect' ? <Spinner small /> : <Plus className="h-4 w-4" aria-hidden="true" />}
              {preview.alreadyInstalled ? 'Update server' : 'Connect'}
            </button>
            <button type="button" className={BTN_GHOST_SM} onClick={() => setPreview(null)}>
              Cancel
            </button>
          </div>
        </div>
      )}
    </div>
  )
}

/** A Jellyfin server to connect again. `request` tells one click from the next. */
interface Reconnect {
  url: string
  request: number
}

/** Install by URL or connect a personal Jellyfin server. Local addresses need approving once. */
function Installer({ onInstalled, reconnect }: { onInstalled: () => void; reconnect: Reconnect | null }) {
  const [params] = useSearchParams()
  const [tab, setTab] = useState<'url' | 'jellyfin'>('url')
  const [url, setUrl] = useState(params.get('url') ?? '')
  const [busy, setBusy] = useState<'preview' | 'install' | 'approve' | null>(null)
  const [preview, setPreview] = useState<ProviderPreview | null>(null)
  const [error, setError] = useState<AppError | null>(null)
  const toast = useToast()

  // An answer about an address that has since been changed is dropped: "Allow" must name what was actually checked.
  const checked = useRef(0)
  const changeUrl = (next: string) => {
    checked.current++
    setUrl(next)
    setError(null)
    setPreview(null)
    setBusy((b) => (b === 'install' ? b : null))
  }
  // A link to this page can carry a new address while it is already open.
  const linked = params.get('url')
  useEffect(() => {
    if (linked) {
      setTab('url')
      changeUrl(linked)
    }
  }, [linked])
  useEffect(() => {
    if (reconnect) setTab('jellyfin')
  }, [reconnect])

  const doPreview = async (target = url) => {
    const mine = ++checked.current
    setBusy('preview')
    setError(null)
    setPreview(null)
    try {
      const found = await api.previewProvider(target)
      if (mine === checked.current) setPreview(found)
    } catch (e) {
      if (mine === checked.current) setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      if (mine === checked.current) setBusy(null)
    }
  }
  const approve = async () => {
    const host = hostOf(url)
    if (!host) return
    const mine = checked.current
    setBusy('approve')
    try {
      await api.approveHost(host)
      toast('ok', `Allowed ${host}`)
      if (mine === checked.current) await doPreview()
    } catch (e) {
      setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
      setBusy(null)
    }
  }
  const install = async () => {
    setBusy('install')
    try {
      const info = await api.installProvider(preview!.manifestUrl)
      toast('ok', `${info.manifest.name} installed`)
      setPreview(null)
      setUrl('')
      onInstalled()
    } catch (e) {
      setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      setBusy(null)
    }
  }

  return (
    <Panel title={tab === 'url' ? 'Install by URL' : 'Connect Personal Server (Jellyfin)'}>
      <Segmented
        label="Add extension method"
        value={tab}
        onChange={setTab}
        options={[
          ['url', 'Extension URL'],
          ['jellyfin', 'Jellyfin server'],
        ]}
      />
      {tab === 'jellyfin' ? (
        <JellyfinConnector key={reconnect?.request} onInstalled={onInstalled} initialUrl={reconnect?.url} />
      ) : (
        <>
      <p className="text-xs leading-relaxed text-muted">
        Paste a Stremio add-on <code className="text-pearl">manifest.json</code> link, a <code className="text-pearl">stremio://</code> link or a Nimbus
        provider URL. You'll see what it can do before anything is installed.
      </p>
      <form className="space-y-3" onSubmit={(e) => (e.preventDefault(), url.trim() && doPreview())}>
        <TextField
          value={url}
          onChange={(e) => changeUrl(e.target.value)}
          placeholder="https://example.com/manifest.json"
          aria-label="Extension URL"
          spellCheck={false}
          className="w-full font-mono text-xs"
        />
        <button className={`${BTN_PRIMARY_SM} w-full`} disabled={!url.trim() || busy !== null}>
          {busy === 'preview' ? <Spinner small /> : <Search className="h-4 w-4" aria-hidden="true" />}
          Check extension
        </button>
      </form>
      {error?.code === 'localNeedsApproval' ? (
        <Notice
          kind="warn"
          title="This extension is on your local network"
          actions={
            <>
              <button type="button" className={BTN_PRIMARY_SM} onClick={approve} disabled={busy !== null}>
                <ShieldCheck className="h-4 w-4" aria-hidden="true" /> Allow {hostOf(url)}
              </button>
              <button type="button" className={BTN_GLASS_SM} onClick={() => setError(null)}>
                Cancel
              </button>
            </>
          }
        >
          Nimbus blocks local and private addresses by default so extensions can't reach devices on your network. Only allow this if you run the extension yourself.
        </Notice>
      ) : error ? (
        <ErrorNotice error={error} />
      ) : null}
      {preview && (
        <div className="space-y-3 rounded-lg border border-white/15 bg-white/[0.04] p-3" role="region" aria-label={`Preview of ${preview.manifest.name}`}>
          <div className="flex items-start gap-3">
            <Logo m={preview.manifest} />
            <div className="min-w-0">
              <p className="text-sm font-medium text-pearl">
                {preview.manifest.name} <span className="text-xs font-normal tabular-nums text-muted">v{preview.manifest.version}</span>
              </p>
              <p className="truncate font-mono text-xs text-muted">{preview.manifest.id}</p>
            </div>
          </div>
          {preview.manifest.description && <p className="text-sm text-mist">{preview.manifest.description}</p>}
          <Capabilities m={preview.manifest} />
          <div className="space-y-1.5">
            <Trust trust={preview.trust} />
            <p className="text-xs leading-relaxed text-muted">{TRUST[preview.trust].help}</p>
          </div>
          <MaskedUrl url={preview.manifestUrl} />
          <div className="flex gap-2 pt-1">
            <button type="button" className={BTN_PRIMARY_SM} onClick={install} disabled={busy !== null}>
              {busy === 'install' ? <Spinner small /> : <Plus className="h-4 w-4" aria-hidden="true" />}
              {preview.alreadyInstalled ? 'Update' : 'Install'}
            </button>
            <button type="button" className={BTN_GHOST_SM} onClick={() => setPreview(null)}>
              Cancel
            </button>
          </div>
        </div>
      )}
        </>
      )}
    </Panel>
  )
}

/** How the extension has been answering lately: speed and failures since the app started. */
function Health({ h }: { h: ProviderHealth }) {
  if (h.requests === 0) return <span>No requests yet</span>
  const slow = (h.averageMs ?? 0) > 3000
  const failing = h.failures > 0
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-2" title="Based on this extension's most recent requests since Nimbus started. Nothing here is sent anywhere.">
      <span className={failing ? (h.failures * 2 >= h.requests ? TAG_DANGER : TAG_WARN) : slow ? TAG_WARN : TAG_OK}>
        {failing ? `${h.failures} of ${h.requests} failed` : slow ? 'Slow' : 'Healthy'}
      </span>
      <span className="tabular-nums">
        avg {h.averageMs ?? 0} ms · slowest {h.slowestMs ?? 0} ms
      </span>
      {h.lastError && (
        <span className="truncate text-danger" title={h.lastError}>
          Last error: {h.lastError}
        </span>
      )}
    </span>
  )
}

/** Why an extension couldn't be loaded, and what can be done about it. */
export function LoadProblem({ p, busy, onAllow, onRetry, onReconnect, onRemove }: { p: ProviderInfo; busy: boolean; onAllow: (host: string) => void; onRetry: () => void; onReconnect: () => void; onRemove: () => void }) {
  const problem = p.problem
  if (!problem) return null
  const blockedHost = problem.code === 'localNeedsApproval' ? problem.host : null
  return (
    <Notice
      kind="warn"
      title="Couldn't load"
      actions={
        <>
          {blockedHost ? (
            <button type="button" className={BTN_PRIMARY_SM} disabled={busy} onClick={() => onAllow(blockedHost)}>
              <ShieldCheck className="h-4 w-4" aria-hidden="true" /> Allow {blockedHost}
            </button>
          ) : (
            <>
              {p.manifest.protocol === 'jellyfin' && (
                <button type="button" className={BTN_PRIMARY_SM} disabled={busy} onClick={onReconnect}>
                  <Server className="h-4 w-4" aria-hidden="true" /> Reconnect
                </button>
              )}
              <button type="button" className={BTN_GLASS_SM} disabled={busy} onClick={onRetry}>
                <RefreshCw className="h-4 w-4" aria-hidden="true" /> Try again
              </button>
            </>
          )}
          <button type="button" className={BTN_GHOST_SM} disabled={busy} onClick={onRemove}>
            Remove
          </button>
        </>
      }
    >
      {blockedHost ? `${blockedHost} is on your own network and isn't an allowed address. Allow it only if you run this extension yourself.` : problem.message}
    </Notice>
  )
}

function ProviderCard({ p, first, last, onChange, onReconnect }: { p: ProviderInfo; first: boolean; last: boolean; onChange: () => void; onReconnect: () => void }) {
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const [inspect, setInspect] = useState(false)
  const [confirming, setConfirming] = useState(false)
  const act = async (f: () => Promise<unknown>, ok?: string) => {
    setBusy(true)
    try {
      await f()
      if (ok) toast('ok', ok)
      onChange()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Action failed')
    } finally {
      setBusy(false)
    }
  }
  const m = p.manifest
  const json = useMemo(() => (inspect ? JSON.stringify(m, null, 2) : ''), [inspect, m])
  return (
    <article aria-label={m.name} className={`space-y-3 rounded-xl p-4 nimbus-glass ${p.enabled ? '' : 'opacity-80'}`}>
      <div className="flex items-start justify-between gap-4">
        <div className="flex min-w-0 items-start gap-3">
          <Logo m={m} off={!p.enabled} />
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <h3 className={CARD_TITLE}>{m.name}</h3>
              <span className="text-xs tabular-nums text-muted">v{m.version}</span>
              <Trust trust={p.trust} />
              {!p.enabled && <span className={TAG}>Disabled</span>}
            </div>
            <p className="mt-0.5 truncate font-mono text-xs text-muted">{m.id}</p>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <Switch checked={p.enabled} disabled={busy} onChange={(v) => act(() => api.setProviderEnabled(m.id, v))} label={`${p.enabled ? 'Disable' : 'Enable'} ${m.name}`} />
          <span className="mx-1.5 h-5 w-px bg-white/10" aria-hidden="true" />
          <button type="button" className={ICON_BTN} disabled={busy || first} onClick={() => act(() => api.moveProvider(m.id, true))} aria-label={`Move ${m.name} up`} title="Higher priority">
            <ArrowUp className="h-4 w-4" aria-hidden="true" />
          </button>
          <button type="button" className={ICON_BTN} disabled={busy || last} onClick={() => act(() => api.moveProvider(m.id, false))} aria-label={`Move ${m.name} down`} title="Lower priority">
            <ArrowDown className="h-4 w-4" aria-hidden="true" />
          </button>
          <button type="button" className={ICON_BTN} disabled={busy} onClick={() => act(() => api.refreshProvider(m.id), 'Manifest refreshed')} aria-label={`Refresh ${m.name}`} title="Re-fetch manifest">
            <RefreshCw className={`h-4 w-4 ${busy ? 'animate-spin' : ''}`} aria-hidden="true" />
          </button>
          <button type="button" className={`${ICON_BTN} hover:text-danger`} disabled={busy} onClick={() => setConfirming(true)} aria-label={`Uninstall ${m.name}`} title="Uninstall">
            <Trash2 className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>
      </div>

      {confirming && (
        <div role="alert" className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-danger/30 bg-danger/[0.08] px-4 py-3 text-sm text-mist">
          Uninstall {m.name}? Its catalogs and streams go away; your library keeps its titles.
          <span className="flex gap-2">
            <button
              type="button"
              autoFocus
              className={BTN_DANGER_SM}
              onClick={() => (setConfirming(false), act(() => api.removeProvider(m.id), `${m.name} removed`))}
            >
              Uninstall
            </button>
            <button type="button" className={BTN_GHOST_SM} onClick={() => setConfirming(false)}>
              Keep
            </button>
          </span>
        </div>
      )}

      <LoadProblem
        p={p}
        busy={busy}
        onAllow={(host) => void act(() => api.approveHost(host), `Allowed ${host}`)}
        onRetry={() => void act(() => api.refreshProvider(m.id), `${m.name} loaded`)}
        onReconnect={onReconnect}
        onRemove={() => setConfirming(true)}
      />

      {m.description && <p className="text-[13px] text-mist">{m.description}</p>}
      <Capabilities m={m} />

      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.06] pt-3 text-xs text-muted">
        {p.problem ? <span>Not in use</span> : <Health h={p.health} />}
        <button
          type="button"
          onClick={() => setInspect((v) => !v)}
          aria-expanded={inspect}
          className="inline-flex cursor-pointer items-center gap-1.5 rounded text-xs font-medium text-muted transition-colors hover:text-pearl nimbus-focus"
        >
          <Code2 className="h-4 w-4" aria-hidden="true" />
          {inspect ? 'Hide JSON' : 'Inspect JSON'}
        </button>
      </div>
      <MaskedUrl url={p.manifestUrl} />
      {inspect && (
        <pre className="max-h-64 overflow-auto rounded-lg border border-white/[0.08] bg-canvas p-4 font-mono text-xs text-mist">{json}</pre>
      )}
    </article>
  )
}

/** Copy the extension list out, or paste one back in: for a reinstall or a new PC. */
function BackupCard({ providers, onRestored }: { providers: ProviderInfo[]; onRestored: () => void }) {
  const toast = useToast()
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState<string[]>([])

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(await api.addonsBackup())
      toast('ok', 'Backup copied. Paste it somewhere safe.')
    } catch {
      toast('error', "Couldn't copy to the clipboard")
    }
  }

  const restore = async () => {
    let entries: BackupEntry[]
    try {
      entries = await api.parseAddonsBackup(text)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : "That backup couldn't be read")
      return
    }
    setBusy(true)
    setFailed([])
    const have = new Set(providers.map((p) => p.manifestUrl))
    let added = 0
    let skipped = 0
    const bad: string[] = []
    for (const entry of entries) {
      if (have.has(entry.url)) {
        skipped++
        continue
      }
      try {
        const info = await api.installProvider(entry.url)
        have.add(entry.url) // a backup can list the same address twice
        if (!entry.enabled) await api.setProviderEnabled(info.manifest.id, false)
        added++
      } catch (e) {
        // Show the host only: the full link can contain a private token.
        const host = hostOf(entry.url) ?? 'an extension'
        bad.push(`${host}: ${isAppError(e) ? e.message : 'could not be installed'}`)
      }
    }
    setBusy(false)
    setFailed(bad)
    if (added > 0) onRestored()
    toast(bad.length ? 'error' : 'ok', `Restored ${added}${skipped ? `, ${skipped} already installed` : ''}${bad.length ? `, ${bad.length} failed` : ''}`)
    if (bad.length === 0) setText('')
  }

  return (
    <Panel
      title="Backup and restore"
      action={
        <button type="button" className={BTN_GHOST_SM} onClick={copy} disabled={providers.length === 0}>
          <Copy className="h-4 w-4" aria-hidden="true" /> Copy backup
        </button>
      }
    >
      <p className="text-xs leading-relaxed text-muted">
        Keep your extension list safe, or move it to another PC. The links can contain private tokens, so treat the backup like a password. Extensions on
        your own network still ask for approval.
      </p>
      <label htmlFor="backup-restore" className="sr-only">Extension backup to restore</label>
      <textarea
        id="backup-restore"
        rows={5}
        placeholder="Paste a backup here to restore it"
        value={text}
        disabled={busy}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => e.stopPropagation()}
        className="w-full resize-y rounded-lg border border-white/[0.08] bg-canvas p-3 font-mono text-xs text-pearl outline-none placeholder:text-muted focus-visible:border-accent/60 focus-visible:ring-2 focus-visible:ring-accent/30"
      />
      <button type="button" className={`${BTN_PRIMARY_SM} w-full`} onClick={restore} disabled={busy || !text.trim()}>
        {busy && <Spinner small />} Restore
      </button>
      {failed.length > 0 && (
        <ul className="list-disc space-y-1 pl-5 text-xs text-danger">
          {failed.map((f, i) => (
            <li key={i}>{f}</li>
          ))}
        </ul>
      )}
    </Panel>
  )
}

/** Compact status/setup panel for the zero-knowledge encrypted extension vault. */
function VaultPanel({ onChanged }: { onChanged: () => void }) {
  const toast = useToast()
  const vs = useAsync(() => api.vaultStatus(), [])
  useAppEvents((e) => e.kind === 'syncChanged' && vs.reload())
  const [passphrase, setPassphrase] = useState('')
  const [busy, setBusy] = useState(false)
  const v: VaultStatusView | null = vs.data
  if (!v) return null

  const submit = async () => {
    if (!passphrase.trim() || vaultPassphraseTooShort(!v.hasRemote, passphrase)) return
    setBusy(true)
    try {
      const next = v.hasRemote && !v.unlocked ? await api.vaultUnlock(passphrase) : await api.vaultEnable(passphrase)
      vs.setData(next)
      setPassphrase('')
      onChanged()
      toast('ok', v.hasRemote && !v.unlocked ? 'Vault unlocked' : 'Encrypted extension sync enabled')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Vault action failed')
    } finally {
      setBusy(false)
    }
  }

  return (
    <Panel
      title="Encrypted extension sync"
      action={
        <Link to="/settings?tab=devices" className="text-xs font-medium text-accent-soft hover:underline nimbus-focus rounded">
          Settings
        </Link>
      }
    >
      <p className="text-xs leading-relaxed text-muted">
        Sync your extensions across devices with zero-knowledge AES-256-GCM encryption. Local network addresses still require approval on each device.
      </p>
      {v.enabled && v.unlocked ? (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className={TAG_OK}>
            <Lock className="h-3 w-3" aria-hidden="true" /> Synced &amp; unlocked
          </span>
          <button
            type="button"
            className={BTN_GLASS_SM}
            disabled={busy}
            onClick={async () => {
              setBusy(true)
              try {
                vs.setData(await api.vaultSyncNow())
                toast('ok', 'Vault updated')
              } catch (e) {
                toast('error', isAppError(e) ? e.message : 'Could not update vault')
              } finally {
                setBusy(false)
              }
            }}
          >
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Push vault
          </button>
        </div>
      ) : (
        <form className="space-y-2" onSubmit={(e) => (e.preventDefault(), void submit())}>
          <TextField
            value={passphrase}
            onChange={(e) => setPassphrase(e.target.value)}
            placeholder={v.hasRemote ? 'Enter passphrase or 6-word key to unlock' : `New passphrase (at least ${MIN_VAULT_PASSPHRASE_CHARS} characters)`}
            aria-label="Vault passphrase"
            spellCheck={false}
            className="w-full font-mono text-xs"
          />
          <div className="flex flex-wrap gap-2">
            <button type="submit" className={BTN_PRIMARY_SM} disabled={busy || !passphrase.trim() || vaultPassphraseTooShort(!v.hasRemote, passphrase)}>
              {v.hasRemote ? <Unlock className="h-3.5 w-3.5" aria-hidden="true" /> : <Lock className="h-3.5 w-3.5" aria-hidden="true" />}
              {v.hasRemote ? 'Unlock' : 'Enable'}
            </button>
            {!v.hasRemote && (
              <button
                type="button"
                className={BTN_GLASS_SM}
                disabled={busy}
                onClick={async () => {
                  try {
                    setPassphrase(await api.vaultGeneratePairingKey())
                  } catch (e) {
                    toast('error', isAppError(e) ? e.message : 'Failed to generate key')
                  }
                }}
              >
                <KeyRound className="h-3.5 w-3.5" aria-hidden="true" /> 6-word key
              </button>
            )}
          </div>
        </form>
      )}
      {v.pendingLocalHosts.length > 0 && (
        <div className="space-y-1.5 rounded-lg border border-warn/30 bg-warn/10 p-2.5 text-xs">
          <p className="font-medium text-warn">Unapproved local extensions from vault</p>
          {v.pendingLocalHosts.map((host) => (
            <div key={host} className="flex items-center justify-between gap-2">
              <span className="truncate font-mono text-pearl">{host}</span>
              <button
                type="button"
                className={BTN_GLASS_SM}
                disabled={busy}
                onClick={async () => {
                  setBusy(true)
                  try {
                    await api.approveHost(host)
                    vs.setData(await api.vaultSyncNow())
                    onChanged()
                    toast('ok', `Approved ${host}`)
                  } catch (e) {
                    toast('error', isAppError(e) ? e.message : `Could not approve ${host}`)
                  } finally {
                    setBusy(false)
                  }
                }}
              >
                <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" /> Allow
              </button>
            </div>
          ))}
        </div>
      )}
      {v.lastError && <p className="text-xs text-danger">{v.lastError}</p>}
    </Panel>
  )
}

function Recommended({ onInstalled }: { onInstalled: () => void }) {
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  return (
    <Panel title="Recommended">
      <div className="flex items-start gap-3">
        <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-white/[0.06] text-sm font-medium text-mist">C</div>
        <div className="min-w-0 flex-1">
          <p className="flex items-center gap-2 text-sm font-medium text-pearl">
            Cinemeta <span className={TAG_ACCENT}>Official</span>
          </p>
          <p className="mt-1 text-xs text-muted">Stremio's metadata add-on: popular movies and series, search and details. Provides no streams.</p>
        </div>
      </div>
      <button
        type="button"
        className={`${BTN_GLASS_SM} w-full`}
        disabled={busy}
        onClick={async () => {
          setBusy(true)
          try {
            await api.installProvider(CINEMETA_URL)
            toast('ok', 'Cinemeta installed')
            onInstalled()
          } catch (e) {
            toast('error', isAppError(e) ? e.message : 'Install failed')
          } finally {
            setBusy(false)
          }
        }}
      >
        {busy ? <Spinner small /> : <Plus className="h-4 w-4" aria-hidden="true" />} Install Cinemeta
      </button>
    </Panel>
  )
}

export function AddonsPage() {
  const kiosk = useKiosk()
  const toast = useToast()
  const list = useAsync(() => api.providers(), [])
  useAppEvents((e) => e.kind === 'providersChanged' && list.reload())
  const providers = list.data ?? []
  const hasCinemeta = providers.some((p) => p.manifestUrl === CINEMETA_URL)
  const enabled = providers.filter((p) => p.enabled && !p.problem).length
  const [reconnect, setReconnect] = useState<Reconnect | null>(null)
  const locked = Boolean(kiosk.lock?.enabled && !kiosk.lock.unlocked)

  if (locked) {
    return (
      <div className="space-y-6 pb-8">
        <header>
          <h1 className={PAGE_TITLE}>Extensions</h1>
          <p className={`${PAGE_SUB} max-w-3xl`}>
            Extensions are protected by the Settings PIN lock to prevent accidental changes.
          </p>
        </header>
        <PinLockGate area="Extensions" />
      </div>
    )
  }

  return (
    <div className="space-y-8 pb-8">
      <header className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className={PAGE_TITLE}>Extensions</h1>
          <p className={`${PAGE_SUB} max-w-3xl`}>
            Stremio add-ons and Nimbus providers that supply catalogs, details, streams and subtitles. The order sets which one wins when several answer.
          </p>
        </div>
        {kiosk.lock?.enabled && (
          <button
            type="button"
            className={BTN_GLASS_SM}
            onClick={() => void kiosk.relock().then(() => toast('info', 'Extensions locked'))}
          >
            <Lock className="h-4 w-4" aria-hidden="true" />
            Lock extensions
          </button>
        )}
      </header>

      <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-12">
        <section aria-label="Installed extensions" className="space-y-3 lg:col-span-7">
          <h2 className="text-base font-medium text-pearl">
            Installed <span className="ml-1 text-[13px] font-normal tabular-nums text-muted">{enabled} of {providers.length} enabled</span>
          </h2>
          {list.loading && !list.data && (
            <div className="space-y-4">
              <span className="sr-only" role="status">Loading</span>
              {[0, 1].map((i) => (
                <div key={i} aria-hidden="true" className="h-36 rounded-xl bg-white/[0.05]" />
              ))}
            </div>
          )}
          {list.error && <ErrorNotice error={list.error} onRetry={list.reload} />}
          {list.data && providers.length === 0 && (
            <div className="rounded-xl p-6 text-center text-[13px] text-muted nimbus-glass">No extensions installed yet. Install one by URL, or start with Cinemeta.</div>
          )}
          {providers.map((p, i) => (
            <ProviderCard key={p.manifest.id} p={p} first={i === 0} last={i === providers.length - 1} onChange={list.reload} onReconnect={() => setReconnect((r) => ({ url: p.manifestUrl, request: (r?.request ?? 0) + 1 }))} />
          ))}
        </section>

        <div className="space-y-3 lg:sticky lg:top-0 lg:col-span-5">
          <Installer onInstalled={list.reload} reconnect={reconnect} />
          {!hasCinemeta && list.data && <Recommended onInstalled={list.reload} />}
          <VaultPanel onChanged={list.reload} />
          <BackupCard providers={providers} onRestored={list.reload} />
        </div>
      </div>
    </div>
  )
}
