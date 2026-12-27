import { useCallback, useEffect, useState } from 'react'
import { RefreshCw } from 'lucide-react'
import { useToast } from '../../app/state'
import { api, isAppError } from '../../services/api'
import type { NetworkAdapter, TorrentBindStatus } from '../../services/types'
import { CustomSelect, Switch, type SelectOption } from '../../components/controls'
import { BTN_GLASS_SM } from '../../components/glass'
import { Row, TAG_ACCENT, TAG_WARN } from './rows'

export function formatAdapterOption(adapter: NetworkAdapter): string {
  const primaryIp = adapter.ips[0]
  const base = primaryIp ? `${adapter.name} — ${primaryIp}` : adapter.name
  return adapter.isLikelyVpn ? `${base} (VPN)` : base
}

/** Build the adapter dropdown options, preserving a disconnected saved adapter fail-closed. */
export function buildAdapterOptions({
  selected,
  adapters,
  adaptersLoaded,
}: {
  selected: string
  adapters: NetworkAdapter[]
  adaptersLoaded: boolean
}): SelectOption[] {
  const matched = selected ? adapters.find((a) => a.name === selected) : undefined
  const disconnected = Boolean(selected) && adaptersLoaded && !matched
  const options: SelectOption[] = []
  if (selected && !matched) {
    options.push({
      value: selected,
      label: disconnected ? `${selected} (Disconnected — torrents blocked)` : selected,
    })
  }
  if (!selected) {
    options.push({
      value: '',
      disabled: true,
      label: adaptersLoaded
        ? adapters.length === 0
          ? 'No active adapters found'
          : 'Select an adapter…'
        : 'Loading adapters…',
    })
  }
  for (const a of adapters) {
    options.push({ value: a.name, label: formatAdapterOption(a) })
  }
  return options
}

export function TorrentBindControls({
  status,
  adapters,
  adaptersLoaded,
  loadingAdapters,
  saving,
  onToggle,
  onSelectAdapter,
  onRefresh,
}: {
  status: TorrentBindStatus | null
  adapters: NetworkAdapter[]
  adaptersLoaded: boolean
  loadingAdapters: boolean
  saving: boolean
  onToggle: (enabled: boolean) => void
  onSelectAdapter: (adapter: string) => void
  onRefresh: () => void
}) {
  if (!status) return null
  // Without an adapter to bind to, "on" would protect nothing.
  const nothingToBind = !status.enabled && !status.savedAdapter && !adapters[0]

  const refreshBtn = (
    <button
      type="button"
      data-nav
      className={BTN_GLASS_SM}
      disabled={loadingAdapters || saving}
      onClick={onRefresh}
      aria-label="Refresh network adapters"
    >
      <RefreshCw className={`h-3.5 w-3.5 ${loadingAdapters ? 'animate-spin' : ''}`} aria-hidden="true" />
      Refresh
    </button>
  )

  if (status.envOverride) {
    const envAdapter = status.envOverride
    const matched = adapters.find((a) => a.name === envAdapter)
    const disconnected = adaptersLoaded && !matched
    return (
      <>
        <Row
          label="Bind torrents to a specific network adapter"
          help={
            <>
              Locked by the <code className="font-mono text-pearl">NIMBUS_TORRENT_BIND</code> environment variable for this session.
              {disconnected && (
                <span role="status" className="mt-1.5 block text-warn">
                  {envAdapter} (Disconnected — torrents blocked). Reconnect your VPN and click Refresh to verify it is back.
                </span>
              )}
            </>
          }
        >
          <span className={TAG_ACCENT}>Locked by NIMBUS_TORRENT_BIND</span>
        </Row>
        <Row
          label="Active torrent adapter"
          help={
            matched?.ips[0]
              ? `All torrent traffic is pinned to ${matched.name} (${matched.ips[0]}).`
              : disconnected
                ? `Waiting for ${envAdapter} to reconnect. Torrents remain blocked until it is available.`
                : `All torrent traffic is pinned to ${envAdapter}.`
          }
        >
          {disconnected ? (
            <span className={TAG_WARN}>{envAdapter} (Disconnected — torrents blocked)</span>
          ) : (
            <>
              <span className="text-[13px] font-medium text-pearl">
                {matched ? formatAdapterOption(matched) : envAdapter}
              </span>
              {matched?.isLikelyVpn && <span className={TAG_ACCENT}>VPN</span>}
            </>
          )}
          {refreshBtn}
        </Row>
      </>
    )
  }

  const selected = status.savedAdapter ?? ''
  const matched = selected ? adapters.find((a) => a.name === selected) : undefined
  const disconnected = Boolean(selected) && adaptersLoaded && !matched

  return (
    <>
      <Row
        label="Bind torrents to a specific network adapter"
        help={
          <>
            Pin torrent traffic to a specific interface (such as a VPN adapter) so torrents fail closed instead of leaking if the VPN drops. Stays on this device.
            {nothingToBind && !loadingAdapters && (
              <span role="status" className="mt-1.5 block text-warn">
                No network adapters found. Connect your VPN or network and click Refresh to turn this on.
              </span>
            )}
          </>
        }
      >
        {nothingToBind && refreshBtn}
        <Switch
          checked={status.enabled}
          onChange={onToggle}
          disabled={saving || nothingToBind}
          label="Bind torrents to a specific network adapter"
        />
      </Row>
      {status.enabled && (
        <Row
          label="Network adapter"
          help={
            disconnected ? (
              <>
                Torrents stay blocked while this adapter is offline and will not fall back to another interface.
                <span role="status" className="mt-1.5 block text-warn">
                  {selected} (Disconnected — torrents blocked). Reconnect your VPN and click Refresh to verify it is back.
                </span>
              </>
            ) : !selected ? (
              <span role="status" className="text-warn">
                Torrents are blocked until you choose an adapter.
                {adaptersLoaded && adapters.length === 0 && ' None were found: connect your VPN or network and click Refresh.'}
              </span>
            ) : (
              'VPN adapters are listed first. Changing this setting applies to the next torrent you play without restarting Nimbus.'
            )
          }
        >
          {matched?.isLikelyVpn && <span className={TAG_ACCENT}>VPN</span>}
          {disconnected && <span className={TAG_WARN}>Disconnected</span>}
          <span className="inline-flex max-w-[18rem] items-center">
            <CustomSelect
              options={buildAdapterOptions({ selected, adapters, adaptersLoaded })}
              value={selected}
              onChange={onSelectAdapter}
              disabled={saving || (!selected && adapters.length === 0)}
              aria-label="Torrent network adapter"
            />
          </span>
          {refreshBtn}
        </Row>
      )}
    </>
  )
}

export function TorrentBindSection() {
  const toast = useToast()
  const [status, setStatus] = useState<TorrentBindStatus | null>(null)
  const [adapters, setAdapters] = useState<NetworkAdapter[]>([])
  const [adaptersLoaded, setAdaptersLoaded] = useState(false)
  const [loadingAdapters, setLoadingAdapters] = useState(false)
  const [saving, setSaving] = useState(false)

  const refresh = useCallback(async () => {
    setLoadingAdapters(true)
    try {
      const [bindRes, adaptersRes] = await Promise.all([
        api.torrentBind().catch(() => null),
        api.networkAdapters().catch(() => null),
      ])
      if (bindRes) setStatus(bindRes)
      if (adaptersRes) {
        setAdapters(adaptersRes)
        setAdaptersLoaded(true)
      }
    } finally {
      setLoadingAdapters(false)
    }
  }, [])

  useEffect(() => {
    void refresh()
  }, [refresh])

  const saveBind = async (enabled: boolean, adapter: string | null) => {
    setSaving(true)
    try {
      const updated = await api.setTorrentBind(enabled, adapter)
      setStatus(updated)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not update torrent adapter binding')
    } finally {
      setSaving(false)
    }
  }

  const onToggle = (enabled: boolean) => {
    if (!status) return
    // Preserve any previously saved adapter (even if currently disconnected); only pick the top
    // detected adapter (VPN-first) when enabling for the first time with no saved adapter.
    const nextAdapter = enabled ? (status.savedAdapter ?? adapters[0]?.name ?? null) : status.savedAdapter
    void saveBind(enabled, nextAdapter)
  }

  const onSelectAdapter = (adapter: string) => {
    if (!adapter) return
    void saveBind(true, adapter)
  }

  return (
    <TorrentBindControls
      status={status}
      adapters={adapters}
      adaptersLoaded={adaptersLoaded}
      loadingAdapters={loadingAdapters}
      saving={saving}
      onToggle={onToggle}
      onSelectAdapter={onSelectAdapter}
      onRefresh={() => void refresh()}
    />
  )
}
