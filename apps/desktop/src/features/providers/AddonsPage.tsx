import { useState, type ReactNode } from 'react'
import { useSearchParams } from 'react-router-dom'
import { AlertTriangle, ArrowDown, ArrowUp, Clock, Code2, Copy, Plus, RefreshCw, Search, ShieldCheck, Trash2 } from 'lucide-react'
import { MaskedUrl } from '../../components/Masked'
import { api, isAppError } from '../../services/api'
import { artUrl } from '../../services/artwork'
import type { AppError, BackupEntry, ProviderHealth, ProviderInfo, ProviderManifest, ProviderPreview } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { ErrorNotice, Notice, Spinner } from '../../components/ui'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM, PAGE_SUB, PAGE_TITLE } from '../../components/glass'
import { Switch, TextField } from '../../components/controls'
import { CINEMETA_URL } from '../home/HomePage'
import { typeLabel } from '../../services/format'

const RES_LABEL: Record<string, string> = { catalog: 'Catalogs', meta: 'Details', stream: 'Streams', subtitles: 'Subtitles' }

const TAG = 'inline-flex items-center gap-1 rounded-md border border-white/10 bg-white/[0.05] px-1.5 py-0.5 text-[11px] font-medium text-mist'
const TAG_ACCENT = 'inline-flex items-center gap-1 rounded-md border border-celeste/40 bg-celeste/15 px-1.5 py-0.5 text-[11px] font-medium text-celeste-soft'
const TAG_WARN = 'inline-flex items-center gap-1 rounded-md border border-warn/30 bg-warn/10 px-1.5 py-0.5 text-[11px] font-medium text-warn'
const TAG_DANGER = 'inline-flex items-center gap-1 rounded-md border border-danger/30 bg-danger/10 px-1.5 py-0.5 text-[11px] font-medium text-danger'
const TAG_OK = 'inline-flex items-center gap-1 rounded-md border border-ok/30 bg-ok/10 px-1.5 py-0.5 text-[11px] font-medium text-ok'
const ICON_BTN =
  'flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl disabled:cursor-not-allowed disabled:opacity-35 nimbus-focus'
const CARD_TITLE = 'font-display text-lg font-bold text-pearl'

function Logo({ m, off }: { m: ProviderManifest; off?: boolean }) {
  // The address that failed, so a different logo (a refreshed manifest, another add-on previewed) gets its chance.
  const [brokenSrc, setBrokenSrc] = useState<string | null>(null)
  return (
    <div className={`flex h-11 w-11 shrink-0 items-center justify-center overflow-hidden rounded-xl border border-white/10 bg-white/[0.05] font-display text-lg font-bold text-celeste ${off ? 'opacity-45 grayscale' : ''}`}>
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
        <span className={TAG_ACCENT}>{m.protocol === 'stremio' ? 'Stremio add-on' : 'Nimbus provider'}</span>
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

/** Host and port of a URL the user typed, for the "allow local add-on" prompt. */
function hostOf(raw: string): string | null {
  try {
    const u = new URL(raw.includes('://') ? raw.replace(/^stremio:\/\//, 'https://') : `https://${raw}`)
    return u.host
  } catch {
    return null
  }
}

function Panel({ title, action, children, label }: { title: string; action?: ReactNode; children: ReactNode; label?: string }) {
  return (
    <section aria-label={label ?? title} className="space-y-4 rounded-[18px] p-6 nimbus-glass">
      <div className="flex items-center justify-between gap-2">
        <h2 className={CARD_TITLE}>{title}</h2>
        {action}
      </div>
      {children}
    </section>
  )
}

/** Install by URL: check the manifest first (what it can do), then install. Local addresses need approving once. */
function Installer({ onInstalled }: { onInstalled: () => void }) {
  const [params] = useSearchParams()
  const [url, setUrl] = useState(params.get('url') ?? '')
  const [busy, setBusy] = useState<'preview' | 'install' | 'approve' | null>(null)
  const [preview, setPreview] = useState<ProviderPreview | null>(null)
  const [error, setError] = useState<AppError | null>(null)
  const toast = useToast()

  const doPreview = async (target = url) => {
    setBusy('preview')
    setError(null)
    setPreview(null)
    try {
      setPreview(await api.previewProvider(target))
    } catch (e) {
      setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      setBusy(null)
    }
  }
  const approve = async () => {
    const host = hostOf(url)
    if (!host) return
    setBusy('approve')
    try {
      await api.approveHost(host)
      toast('ok', `Allowed ${host}`)
      await doPreview()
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
    <Panel title="Install by URL">
      <p className="text-xs leading-relaxed text-muted">
        Paste a Stremio add-on <code className="text-pearl">manifest.json</code> link, a <code className="text-pearl">stremio://</code> link or a Nimbus
        provider URL. You'll see what it can do before anything is installed.
      </p>
      <form className="space-y-3" onSubmit={(e) => (e.preventDefault(), url.trim() && doPreview())}>
        <TextField
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://example.com/manifest.json"
          aria-label="Extension URL"
          spellCheck={false}
          className="w-full font-mono text-xs"
        />
        <button className={`${BTN_PRIMARY_SM} w-full py-2.5 text-sm`} disabled={!url.trim() || busy !== null}>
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
                <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" /> Allow {hostOf(url)}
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
        <div className="space-y-3 rounded-xl border border-celeste/30 bg-celeste/[0.06] p-4" role="region" aria-label={`Preview of ${preview.manifest.name}`}>
          <div className="flex items-start gap-3">
            <Logo m={preview.manifest} />
            <div className="min-w-0">
              <p className="font-display text-base font-bold text-pearl">
                {preview.manifest.name} <span className="text-xs font-normal tabular-nums text-muted">v{preview.manifest.version}</span>
              </p>
              <p className="truncate font-mono text-xs text-celeste">{preview.manifest.id}</p>
            </div>
          </div>
          {preview.manifest.description && <p className="text-sm text-mist">{preview.manifest.description}</p>}
          <Capabilities m={preview.manifest} />
          <MaskedUrl url={preview.manifestUrl} />
          <div className="flex gap-2 pt-1">
            <button type="button" className={BTN_PRIMARY_SM} onClick={install} disabled={busy !== null}>
              {busy === 'install' ? <Spinner small /> : <Plus className="h-3.5 w-3.5" aria-hidden="true" />}
              {preview.alreadyInstalled ? 'Update' : 'Install'}
            </button>
            <button type="button" className={BTN_GHOST_SM} onClick={() => setPreview(null)}>
              Cancel
            </button>
          </div>
        </div>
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

function ProviderCard({ p, first, last, onChange }: { p: ProviderInfo; first: boolean; last: boolean; onChange: () => void }) {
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
  return (
    <article aria-label={m.name} className={`space-y-4 rounded-[18px] p-5 nimbus-glass ${p.enabled ? '' : 'opacity-80'}`}>
      <div className="flex items-start justify-between gap-4">
        <div className="flex min-w-0 items-start gap-3.5">
          <Logo m={m} off={!p.enabled} />
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2.5">
              <h3 className={CARD_TITLE}>{m.name}</h3>
              <span className="text-xs tabular-nums text-muted">v{m.version}</span>
              {!p.enabled && <span className={TAG}>Disabled</span>}
            </div>
            <p className="mt-0.5 truncate font-mono text-xs text-celeste">{m.id}</p>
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
        <div role="alert" className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-danger/30 bg-danger/[0.08] px-4 py-3 text-sm text-mist">
          Uninstall {m.name}? Its catalogs and streams go away; your library keeps its titles.
          <span className="flex gap-2">
            <button
              type="button"
              autoFocus
              className="inline-flex cursor-pointer items-center rounded-xl bg-danger px-4 py-2 text-xs font-semibold text-canvas hover:bg-danger/90 nimbus-focus"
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

      {m.description && <p className="text-sm leading-relaxed text-mist">{m.description}</p>}
      <Capabilities m={m} />

      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.06] pt-3 text-xs text-muted">
        <Health h={p.health} />
        <button
          type="button"
          onClick={() => setInspect((v) => !v)}
          aria-expanded={inspect}
          className="inline-flex cursor-pointer items-center gap-1.5 rounded text-xs font-medium text-pearl transition-colors hover:text-celeste nimbus-focus"
        >
          <Code2 className="h-3.5 w-3.5" aria-hidden="true" />
          {inspect ? 'Hide JSON' : 'Inspect JSON'}
        </button>
      </div>
      <MaskedUrl url={p.manifestUrl} />
      {inspect && (
        <pre className="max-h-64 overflow-auto rounded-xl border border-white/[0.08] bg-canvas p-4 font-mono text-xs text-mist">{JSON.stringify(m, null, 2)}</pre>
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
      toast('error', "Couldn't copy to the clipboard.")
    }
  }

  const restore = async () => {
    let entries: BackupEntry[]
    try {
      entries = await api.parseAddonsBackup(text)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : "That backup couldn't be read.")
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
    toast(bad.length ? 'error' : 'ok', `Restored ${added}${skipped ? `, ${skipped} already installed` : ''}${bad.length ? `, ${bad.length} failed` : ''}.`)
    if (bad.length === 0) setText('')
  }

  return (
    <Panel
      title="Backup and restore"
      action={
        <button type="button" className={BTN_GHOST_SM} onClick={copy} disabled={providers.length === 0}>
          <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy backup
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
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => e.stopPropagation()}
        className="w-full resize-y rounded-xl border border-white/[0.08] bg-canvas p-3.5 font-mono text-xs text-pearl outline-none placeholder:text-faint focus-visible:border-celeste/60 focus-visible:ring-2 focus-visible:ring-celeste/30"
      />
      <button type="button" className={`${BTN_PRIMARY_SM} w-full py-2.5 text-sm`} onClick={restore} disabled={busy || !text.trim()}>
        {busy && <Spinner small />} Restore
      </button>
      {failed.length > 0 && (
        <ul className="list-disc space-y-1 pl-5 text-xs text-danger">
          {failed.map((f) => (
            <li key={f}>{f}</li>
          ))}
        </ul>
      )}
    </Panel>
  )
}

function Recommended({ onInstalled }: { onInstalled: () => void }) {
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  return (
    <Panel title="Recommended">
      <div className="flex items-start gap-3.5">
        <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl border border-white/10 bg-white/[0.05] font-display text-lg font-bold text-celeste">C</div>
        <div className="min-w-0 flex-1">
          <p className="flex items-center gap-2 font-display text-base font-bold text-pearl">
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
        {busy ? <Spinner small /> : <Plus className="h-3.5 w-3.5" aria-hidden="true" />} Install Cinemeta
      </button>
    </Panel>
  )
}

export function AddonsPage() {
  const list = useAsync(() => api.providers(), [])
  useAppEvents((e) => e.kind === 'providersChanged' && list.reload())
  const providers = list.data ?? []
  const hasCinemeta = providers.some((p) => p.manifestUrl === CINEMETA_URL)
  const enabled = providers.filter((p) => p.enabled).length

  return (
    <div className="space-y-8 pb-14">
      <header>
        <h1 className={PAGE_TITLE}>Extensions</h1>
        <p className={`${PAGE_SUB} max-w-3xl`}>
          Catalogs, details, streams and subtitles come from extensions (Stremio add-ons and Nimbus providers). Order sets priority when several answer;
          turning one off takes its catalogs and streams away right away.
        </p>
      </header>

      <div className="grid grid-cols-1 items-start gap-6 xl:grid-cols-12">
        <section aria-label="Installed extensions" className="space-y-4 xl:col-span-7">
          <h2 className="font-display text-xl font-semibold text-pearl">
            Installed <span className="text-sm font-normal tabular-nums text-muted">({enabled} of {providers.length} enabled)</span>
          </h2>
          {list.loading && !list.data && (
            <div aria-hidden="true" className="space-y-4">
              <span className="sr-only" role="status">Loading</span>
              {[0, 1].map((i) => (
                <div key={i} className="h-44 animate-pulse rounded-[18px] bg-white/[0.05]" />
              ))}
            </div>
          )}
          {list.error && <ErrorNotice error={list.error} onRetry={list.reload} />}
          {list.data && providers.length === 0 && (
            <div className="rounded-[18px] p-8 text-center text-sm text-muted nimbus-glass">No extensions installed yet. Install one by URL, or start with Cinemeta.</div>
          )}
          {providers.map((p, i) => (
            <ProviderCard key={p.manifest.id} p={p} first={i === 0} last={i === providers.length - 1} onChange={list.reload} />
          ))}
        </section>

        <div className="space-y-6 xl:sticky xl:top-4 xl:col-span-5">
          <Installer onInstalled={list.reload} />
          {!hasCinemeta && list.data && <Recommended onInstalled={list.reload} />}
          <BackupCard providers={providers} onRestored={list.reload} />
        </div>
      </div>
    </div>
  )
}
