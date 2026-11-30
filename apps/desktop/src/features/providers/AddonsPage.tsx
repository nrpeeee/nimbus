import { MaskedUrl } from '../../components/Masked'
import { useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import { artUrl } from '../../services/artwork'
import type { AppError, BackupEntry, ProviderHealth, ProviderInfo, ProviderManifest, ProviderPreview } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { ErrorNotice, Loading, Notice, Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { CINEMETA_URL } from '../home/HomePage'
import { typeLabel } from '../../services/format'

const RES_LABEL: Record<string, string> = { catalog: 'Catalogs', meta: 'Details', stream: 'Streams', subtitles: 'Subtitles' }

function Logo({ m, off }: { m: ProviderManifest; off?: boolean }) {
  // The address that failed, so a different logo (a refreshed manifest, another add-on previewed) gets its chance.
  const [brokenSrc, setBrokenSrc] = useState<string | null>(null)
  return (
    <div className={`provider-logo${off ? ' off' : ''}`}>
      {m.logo && brokenSrc !== m.logo ? <img src={artUrl(m.logo)} alt="" referrerPolicy="no-referrer" onError={() => setBrokenSrc(m.logo ?? null)} /> : m.name.slice(0, 1).toUpperCase()}
    </div>
  )
}

function Capabilities({ m }: { m: ProviderManifest }) {
  const resources = [...new Set(m.resources.map((r) => r.resource))]
  const sourcesOnly = resources.includes('stream') && m.catalogs.length === 0
  return (
    <>
    <div className="cap-row">
      <span className={`chip ${m.protocol === 'stremio' ? 'accent' : 'violet'}`}>{m.protocol === 'stremio' ? 'Stremio add-on' : 'Nimbus provider'}</span>
      {resources.map((r) => <span key={r} className="chip">{RES_LABEL[r] ?? r}</span>)}
      {m.types.length > 0 && <span className="chip">{m.types.map((t) => typeLabel(t, true)).join(' · ')}</span>}
      {m.catalogs.length > 0 && <span className="chip">{m.catalogs.length} catalog{m.catalogs.length > 1 ? 's' : ''}</span>}
      {m.expiringUrls && <span className="chip"><Icon.Clock />Expiring links</span>}
      {m.requiresAuth && <span className="chip warn"><Icon.Alert />Needs configuration</span>}
    </div>
    {sourcesOnly && (
      <div className="muted" style={{ fontSize: 12.5, marginTop: 8 }}>
        Sources only — it won’t add rows to Home or Discover. Open a title and choose Sources.
      </div>
    )}
    </>
  )
}

/** Shown inside Settings: the section heading there says what add-ons are. */
export const ADDONS_ABOUT = "Catalogs, details, sources and subtitles come from add-ons. Order sets priority when several answer. Stream-only add-ons appear under Sources on a title; they don't add rows to Home or Discover."

/** Host and port of a URL the user typed, for the "allow local add-on" prompt. */
function hostOf(raw: string): string | null {
  try {
    const u = new URL(raw.includes('://') ? raw.replace(/^stremio:\/\//, 'https://') : `https://${raw}`)
    return u.host
  } catch {
    return null
  }
}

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
    <div className="card install">
      <form className="install-row" onSubmit={(e) => (e.preventDefault(), url.trim() && doPreview())}>
        <input className="input" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://example.com/manifest.json or stremio://…" aria-label="Add-on URL" spellCheck={false} />
        <button className="btn primary" disabled={!url.trim() || busy !== null}>{busy === 'preview' ? <Spinner small /> : <Icon.Search />} Check</button>
      </form>
      {error?.code === 'localNeedsApproval' ? (
        <Notice
          kind="warn"
          title="This add-on is on your local network"
          actions={<>
            <button className="btn primary sm" onClick={approve} disabled={busy !== null}><Icon.Shield /> Allow {hostOf(url)}</button>
            <button className="btn sm" onClick={() => setError(null)}>Cancel</button>
          </>}
        >
          Nimbus blocks local and private addresses by default so add-ons can't reach devices on your network. Only allow this if you run the add-on yourself.
        </Notice>
      ) : error ? (
        <ErrorNotice error={error} />
      ) : null}
      {preview && (
        <div className="preview">
          <Logo m={preview.manifest} />
          <div style={{ minWidth: 0 }}>
            <div style={{ fontWeight: 750, fontSize: 16 }}>{preview.manifest.name} <span className="faint" style={{ fontWeight: 500, fontSize: 13 }}>v{preview.manifest.version}</span></div>
            {preview.manifest.description && <p className="muted" style={{ margin: '4px 0 10px', fontSize: 13.5 }}>{preview.manifest.description}</p>}
            <Capabilities m={preview.manifest} />
            <div className="url-line" style={{ marginTop: 10 }}><MaskedUrl url={preview.manifestUrl} /></div>
            <div style={{ display: 'flex', gap: 8, marginTop: 14 }}>
              <button className="btn primary" onClick={install} disabled={busy !== null}>
                {busy === 'install' ? <Spinner small /> : <Icon.Plus />} {preview.alreadyInstalled ? 'Update' : 'Install'}
              </button>
              <button className="btn ghost" onClick={() => setPreview(null)}>Cancel</button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}

/** How the add-on has been answering lately: speed and failures since the app started. */
function Health({ h }: { h: ProviderHealth }) {
  if (h.requests === 0) return <div className="health"><span>No requests yet</span></div>
  const slow = (h.averageMs ?? 0) > 3000
  const failing = h.failures > 0
  return (
    <div className="health" title="Based on this add-on's most recent requests since Nimbus started. Nothing here is sent anywhere.">
      <span className={`chip ${failing ? (h.failures * 2 >= h.requests ? 'danger' : 'warn') : slow ? 'warn' : 'accent'}`}>
        {failing ? `${h.failures} of ${h.requests} failed` : slow ? 'Slow' : 'Healthy'}
      </span>
      <span>avg {h.averageMs ?? 0} ms · slowest {h.slowestMs ?? 0} ms</span>
      {h.lastError && <span className="err" title={h.lastError}>Last error: {h.lastError}</span>}
    </div>
  )
}

function ProviderRow({ p, first, last, onChange }: { p: ProviderInfo; first: boolean; last: boolean; onChange: () => void }) {
  const toast = useToast()
  const [busy, setBusy] = useState(false)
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
    <div className="card provider">
      <Logo m={m} off={!p.enabled} />
      <div style={{ minWidth: 0 }}>
        <div className="name">{m.name} <span className="faint" style={{ fontWeight: 500, fontSize: 12.5 }}>v{m.version}</span>{!p.enabled && <span className="chip">Disabled</span>}</div>
        {m.description && <div className="desc">{m.description}</div>}
        <Capabilities m={m} />
        <Health h={p.health} />
        <div className="url-line" style={{ marginTop: 8 }}><MaskedUrl url={p.manifestUrl} /></div>
      </div>
      <div className="actions">
        <input className="switch" type="checkbox" checked={p.enabled} disabled={busy} onChange={(e) => act(() => api.setProviderEnabled(m.id, e.target.checked))} aria-label={`${p.enabled ? 'Disable' : 'Enable'} ${m.name}`} />
        <button className="icon-btn" disabled={busy || first} onClick={() => act(() => api.moveProvider(m.id, true))} aria-label="Move up" title="Higher priority"><Icon.ArrowUp /></button>
        <button className="icon-btn" disabled={busy || last} onClick={() => act(() => api.moveProvider(m.id, false))} aria-label="Move down" title="Lower priority"><Icon.ArrowDown /></button>
        <button className="icon-btn" disabled={busy} onClick={() => act(() => api.refreshProvider(m.id), 'Manifest refreshed')} aria-label="Refresh" title="Re-fetch manifest"><Icon.Refresh /></button>
        <button className="icon-btn" disabled={busy} onClick={() => confirm(`Remove ${m.name}?`) && act(() => api.removeProvider(m.id), `${m.name} removed`)} aria-label="Remove" title="Remove"><Icon.Trash /></button>
      </div>
    </div>
  )
}

/** Copy the add-on list out, or paste one back in: for a reinstall or a new PC. */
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
        let host = 'an add-on'
        host = hostOf(entry.url) ?? host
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
    <div className="card" style={{ padding: 16 }}>
      <p className="muted" style={{ marginTop: 0 }}>
        Keep your add-on list safe, or move it to another PC. The links can contain private tokens, so treat the backup like a password. Add-ons on your own network still ask for approval.
      </p>
      <div style={{ display: 'flex', gap: 8, marginBottom: 12 }}>
        <button className="btn sm" onClick={copy} disabled={providers.length === 0}>Copy backup</button>
      </div>
      <textarea
        className="input"
        style={{ width: '100%', minHeight: 90, fontFamily: 'var(--mono, monospace)' }}
        placeholder="Paste a backup here to restore it"
        aria-label="Add-on backup to restore"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => e.stopPropagation()}
      />
      <div style={{ display: 'flex', gap: 8, marginTop: 8, alignItems: 'center' }}>
        <button className="btn primary sm" onClick={restore} disabled={busy || !text.trim()}>{busy ? <Spinner small /> : null} Restore</button>
      </div>
      {failed.length > 0 && (
        <ul className="muted" style={{ marginTop: 10 }}>
          {failed.map((f) => <li key={f}>{f}</li>)}
        </ul>
      )}
    </div>
  )
}

/** `part` splits the page for Settings: managing add-ons, or backing up the list. */
export function AddonsPage({ part = 'all' }: { part?: 'all' | 'manage' | 'backup' } = {}) {
  const list = useAsync(() => api.providers(), [])
  const toast = useToast()
  const [cinemetaBusy, setCinemetaBusy] = useState(false)
  useAppEvents((e) => e.kind === 'providersChanged' && list.reload())
  const providers = list.data ?? []
  const hasCinemeta = providers.some((p) => p.manifestUrl === CINEMETA_URL)

  return (
    <>
      {part !== 'backup' && (<>
      <section className="section">
        <Installer onInstalled={list.reload} />
      </section>
      {!hasCinemeta && list.data && (
        <section className="section">
          <div className="section-title"><h2>Recommended</h2></div>
          <div className="card provider">
            <div className="provider-logo">C</div>
            <div>
              <div className="name">Cinemeta <span className="chip accent">Official</span></div>
              <div className="desc">Stremio's metadata add-on: popular movies and series, search and details. Provides no streams.</div>
            </div>
            <div className="actions">
              <button
                className="btn primary sm"
                disabled={cinemetaBusy}
                onClick={async () => {
                  setCinemetaBusy(true)
                  try {
                    await api.installProvider(CINEMETA_URL)
                    toast('ok', 'Cinemeta installed')
                    list.reload()
                  } catch (e) {
                    toast('error', isAppError(e) ? e.message : 'Install failed')
                  } finally {
                    setCinemetaBusy(false)
                  }
                }}
              >
                {cinemetaBusy ? <Spinner small /> : <Icon.Plus />} Install
              </button>
            </div>
          </div>
        </section>
      )}
      <section className="section">
        <div className="section-title"><h2>Installed</h2><span className="sub">{providers.length}</span></div>
        {list.loading && !list.data && <Loading />}
        {list.error && <ErrorNotice error={list.error} onRetry={list.reload} />}
        {list.data && providers.length === 0 && <p className="muted">No add-ons installed yet.</p>}
        <div className="provider-list">
          {providers.map((p, i) => <ProviderRow key={p.manifest.id} p={p} first={i === 0} last={i === providers.length - 1} onChange={list.reload} />)}
        </div>
      </section>
      </>)}
      {part !== 'manage' && (
      <section className="section">
        <div className="section-title"><h2>Backup and restore</h2></div>
        <BackupCard providers={providers} onRestored={list.reload} />
      </section>
      )}
    </>
  )
}
