import { useCallback, useEffect, useRef, useState } from 'react'
import { AlertTriangle, Clock, House, Lock, LockOpen, Plus, RefreshCw, Server, ShieldCheck, X } from 'lucide-react'
import { api, isAppError, onDeepLink } from '../../services/api'
import { artUrl } from '../../services/artwork'
import { hostOf, typeLabel } from '../../services/format'
import type { AppError, ProviderManifest, ProviderPreview, ProviderTrust } from '../../services/types'
import { useToast } from '../../app/state'
import { useFocusTrap } from '../../components/a11y'
import { MaskedUrl } from '../../components/Masked'
import { ErrorNotice, Notice, Spinner } from '../../components/ui'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM, TAG, TAG_ACCENT, TAG_OK, TAG_WARN } from '../../components/glass'

const RES_LABEL: Record<string, string> = { catalog: 'Catalogs', meta: 'Details', stream: 'Streams', subtitles: 'Subtitles' }

const TRUST: Record<ProviderTrust, { label: string; help: string; className: string; icon: typeof Lock }> = {
  personal: { label: 'Personal server', help: 'Your own media server (direct play).', className: TAG_ACCENT, icon: Server },
  local: { label: 'Local network', help: 'Runs on this computer or your own network, at an address you allowed.', className: TAG, icon: House },
  encrypted: { label: 'Encrypted', help: "Reached over HTTPS, so nobody in between can read or change what it sends. This doesn't vouch for who runs it.", className: TAG_OK, icon: Lock },
  unencrypted: { label: 'Not encrypted', help: 'Reached over plain HTTP: anyone on the way can see your requests and change the answers.', className: TAG_WARN, icon: LockOpen },
}

function AddonLogo({ m }: { m: ProviderManifest }) {
  const [brokenSrc, setBrokenSrc] = useState<string | null>(null)
  return (
    <div className="flex h-11 w-11 shrink-0 items-center justify-center overflow-hidden rounded-xl bg-white/[0.06] text-base font-medium text-mist">
      {m.logo && brokenSrc !== m.logo ? (
        <img
          src={artUrl(m.logo)}
          alt=""
          referrerPolicy="no-referrer"
          className="h-full w-full object-contain p-1.5"
          onError={() => setBrokenSrc(m.logo ?? null)}
        />
      ) : (
        m.name.slice(0, 1).toUpperCase()
      )}
    </div>
  )
}

function Capabilities({ m }: { m: ProviderManifest }) {
  const resources = [...new Set(m.resources.map((r) => r.resource))]
  return (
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
  )
}

/**
 * Confirmation modal triggered by one-click `stremio://` deep links from the browser.
 * Never installs silently: fetches the manifest preview first and lets the user confirm or cancel.
 */
export function DeepLinkInstallModal() {
  const toast = useToast()
  const [queue, setQueue] = useState<string[]>([])
  const [busy, setBusy] = useState<'preview' | 'install' | 'approve' | null>(null)
  const [preview, setPreview] = useState<ProviderPreview | null>(null)
  const [error, setError] = useState<AppError | null>(null)
  const reqId = useRef(0)

  const activeUrl = queue[0] ?? null

  const enqueue = useCallback((urls: string[]) => {
    const clean = urls.map((u) => u.trim()).filter(Boolean)
    if (clean.length === 0) return
    setQueue((prev) => {
      const next = [...prev]
      for (const u of clean) {
        if (!next.includes(u)) next.push(u)
      }
      return next
    })
  }, [])

  // Subscribe to warm-start events and drain any cold-start deep links once mounted.
  useEffect(() => {
    const un = onDeepLink((url) => enqueue([url]))
    api.takePendingDeepLinks().then(enqueue).catch(() => {})
    return un
  }, [enqueue])

  const dismiss = useCallback(() => {
    reqId.current++
    setPreview(null)
    setError(null)
    setBusy(null)
    setQueue((prev) => prev.slice(1))
  }, [])

  const fetchPreview = useCallback(async (url: string) => {
    const mine = ++reqId.current
    setBusy('preview')
    setPreview(null)
    setError(null)
    try {
      const found = await api.previewProvider(url)
      if (mine === reqId.current) setPreview(found)
    } catch (e) {
      if (mine === reqId.current) {
        setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
      }
    } finally {
      if (mine === reqId.current) setBusy(null)
    }
  }, [])

  useEffect(() => {
    if (!activeUrl) return
    void fetchPreview(activeUrl)
  }, [activeUrl, fetchPreview])

  // Escape closes the modal when not mid-install.
  useEffect(() => {
    if (!activeUrl) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && busy !== 'install') {
        e.preventDefault()
        dismiss()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [activeUrl, busy, dismiss])

  if (!activeUrl) return null

  return (
    <DeepLinkDialog
      activeUrl={activeUrl}
      busy={busy}
      preview={preview}
      error={error}
      onDismiss={dismiss}
      onRetry={() => void fetchPreview(activeUrl)}
      onApprove={async () => {
        const host = error?.host || hostOf(activeUrl)
        if (!host) return
        setBusy('approve')
        try {
          await api.approveHost(host)
          toast('ok', `Allowed ${host}`)
          await fetchPreview(activeUrl)
        } catch (e) {
          setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
          setBusy(null)
        }
      }}
      onInstall={async () => {
        if (!preview) return
        setBusy('install')
        try {
          const info = await api.installProvider(preview.manifestUrl)
          toast('ok', preview.alreadyInstalled ? `${info.manifest.name} configuration updated` : `${info.manifest.name} installed`)
          dismiss()
        } catch (e) {
          setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
          setBusy(null)
        }
      }}
    />
  )
}

function DeepLinkDialog({
  activeUrl,
  busy,
  preview,
  error,
  onDismiss,
  onRetry,
  onApprove,
  onInstall,
}: {
  activeUrl: string
  busy: 'preview' | 'install' | 'approve' | null
  preview: ProviderPreview | null
  error: AppError | null
  onDismiss: () => void
  onRetry: () => void
  onApprove: () => Promise<void>
  onInstall: () => Promise<void>
}) {
  const panel = useRef<HTMLDivElement>(null)
  useFocusTrap(panel)
  const trust = preview ? TRUST[preview.trust] : null

  return (
    <div
      data-overlay
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-[2px] animate-fade"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && busy !== 'install') onDismiss()
      }}
    >
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby="deeplink-addon-title"
        data-nav-scope
        className="w-full max-w-[480px] space-y-4 rounded-[14px] p-5 shadow-float nimbus-glass-elevated animate-pop"
      >
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 id="deeplink-addon-title" className="text-base font-medium text-pearl">
              {preview?.alreadyInstalled ? 'Update Add-on Configuration?' : 'Install Add-on?'}
            </h2>
            <p className="mt-0.5 text-xs text-muted">Opened from a browser link. Review before installing.</p>
          </div>
          <button
            type="button"
            onClick={onDismiss}
            disabled={busy === 'install'}
            aria-label="Close"
            className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl disabled:opacity-40 nimbus-focus"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        {busy === 'preview' && (
          <div className="flex items-center gap-3 rounded-xl border border-white/10 bg-white/[0.03] px-4 py-5 text-sm text-mist">
            <Spinner small />
            <span>Checking add-on manifest…</span>
          </div>
        )}

        {error?.code === 'localNeedsApproval' ? (
          <Notice
            kind="warn"
            title="This add-on is on your local network"
            actions={
              <>
                <button type="button" className={BTN_PRIMARY_SM} onClick={() => void onApprove()} disabled={busy !== null}>
                  <ShieldCheck className="h-4 w-4" aria-hidden="true" /> Allow {error.host || hostOf(activeUrl)}
                </button>
                <button type="button" className={BTN_GLASS_SM} onClick={onDismiss} disabled={busy !== null}>
                  Cancel
                </button>
              </>
            }
          >
            Nimbus blocks local and private addresses by default so add-ons can't reach devices on your network. Only allow this if you run the add-on yourself.
          </Notice>
        ) : error ? (
          <div className="space-y-3">
            <ErrorNotice error={error} />
            <div className="flex justify-end gap-2">
              <button type="button" className={BTN_GLASS_SM} onClick={onRetry} disabled={busy !== null}>
                <RefreshCw className="h-4 w-4" aria-hidden="true" /> Try again
              </button>
              <button type="button" className={BTN_GHOST_SM} onClick={onDismiss}>
                Close
              </button>
            </div>
          </div>
        ) : null}

        {preview && (
          <div className="space-y-3.5">
            <div className="flex items-start gap-3 rounded-xl border border-white/10 bg-white/[0.03] p-3.5">
              <AddonLogo m={preview.manifest} />
              <div className="min-w-0 flex-1">
                <p className="text-sm font-medium text-pearl">
                  {preview.manifest.name}{' '}
                  <span className="text-xs font-normal tabular-nums text-muted">v{preview.manifest.version}</span>
                </p>
                <p className="truncate font-mono text-xs text-muted">{preview.manifest.id}</p>
                {preview.manifest.description && (
                  <p className="mt-1.5 text-xs leading-relaxed text-mist">{preview.manifest.description}</p>
                )}
              </div>
            </div>

            <Capabilities m={preview.manifest} />

            {trust && (
              <div className="space-y-1">
                <span className={trust.className} title={trust.help}>
                  <trust.icon className="h-3 w-3" aria-hidden="true" />
                  {trust.label}
                </span>
                <p className="text-xs leading-relaxed text-muted">{trust.help}</p>
              </div>
            )}

            <div className="rounded-lg border border-white/[0.08] bg-white/[0.02] px-3 py-2">
              <MaskedUrl url={preview.manifestUrl} />
            </div>

            {preview.alreadyInstalled && (
              <Notice kind="info" title="Already installed">
                Installing will replace this add-on's saved configuration URL while keeping its priority order and enabled state.
              </Notice>
            )}

            <div className="flex justify-end gap-2 pt-1">
              <button type="button" className={BTN_GHOST_SM} onClick={onDismiss} disabled={busy === 'install'}>
                Cancel
              </button>
              <button type="button" autoFocus className={BTN_PRIMARY_SM} onClick={() => void onInstall()} disabled={busy !== null}>
                {busy === 'install' ? <Spinner small /> : <Plus className="h-4 w-4" aria-hidden="true" />}
                {preview.alreadyInstalled ? 'Update / Replace' : 'Install'}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  )
}
