import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import { TorrentBindControls, buildAdapterOptions, formatAdapterOption } from './TorrentBindSection'
import type { NetworkAdapter, TorrentBindStatus } from '../../services/types'

const VPN_ADAPTER: NetworkAdapter = { name: 'wgpia0', ips: ['10.126.4.145'], isLikelyVpn: true }
const ETH_ADAPTER: NetworkAdapter = { name: 'Ethernet', ips: ['192.168.1.42'], isLikelyVpn: false }
const SAMPLE_ADAPTERS: NetworkAdapter[] = [VPN_ADAPTER, ETH_ADAPTER]

describe('TorrentBindControls', () => {
  it('formats VPN and physical adapter labels cleanly', () => {
    expect(formatAdapterOption(VPN_ADAPTER)).toBe('wgpia0 — 10.126.4.145 (VPN)')
    expect(formatAdapterOption(ETH_ADAPTER)).toBe('Ethernet — 192.168.1.42')
  })

  it('defaults to Off and hides the adapter picker when disabled', () => {
    const status: TorrentBindStatus = {
      enabled: false,
      savedAdapter: null,
      envOverride: null,
      effectiveAdapter: null,
    }
    const html = renderToStaticMarkup(
      <TorrentBindControls
        status={status}
        adapters={SAMPLE_ADAPTERS}
        adaptersLoaded={true}
        loadingAdapters={false}
        saving={false}
        onToggle={vi.fn()}
        onSelectAdapter={vi.fn()}
        onRefresh={vi.fn()}
      />,
    )
    expect(html).toContain('Bind torrents to a specific network adapter')
    expect(html).not.toContain('aria-label="Torrent network adapter"')
    expect(html).not.toContain('checked=""')
  })

  it('shows custom adapter dropdown, VPN badge, and Refresh button when enabled', () => {
    const status: TorrentBindStatus = {
      enabled: true,
      savedAdapter: 'wgpia0',
      envOverride: null,
      effectiveAdapter: 'wgpia0',
    }
    const html = renderToStaticMarkup(
      <TorrentBindControls
        status={status}
        adapters={SAMPLE_ADAPTERS}
        adaptersLoaded={true}
        loadingAdapters={false}
        saving={false}
        onToggle={vi.fn()}
        onSelectAdapter={vi.fn()}
        onRefresh={vi.fn()}
      />,
    )
    expect(html).not.toContain('<select')
    expect(html).toContain('checked=""')
    expect(html).toContain('role="combobox"')
    expect(html).toContain('aria-label="Torrent network adapter"')
    expect(html).toContain('wgpia0 — 10.126.4.145 (VPN)')
    expect(html).toContain('>VPN<')
    expect(html).toContain('aria-label="Refresh network adapters"')

    expect(buildAdapterOptions({ selected: 'wgpia0', adapters: SAMPLE_ADAPTERS, adaptersLoaded: true })).toEqual([
      { value: 'wgpia0', label: 'wgpia0 — 10.126.4.145 (VPN)' },
      { value: 'Ethernet', label: 'Ethernet — 192.168.1.42' },
    ])
  })

  it('keeps a disconnected saved VPN adapter selected fail-closed without falling back to Ethernet', () => {
    const status: TorrentBindStatus = {
      enabled: true,
      savedAdapter: 'wgpia0',
      envOverride: null,
      effectiveAdapter: 'wgpia0',
    }
    const html = renderToStaticMarkup(
      <TorrentBindControls
        status={status}
        adapters={[{ name: 'Ethernet', ips: ['192.168.1.42'], isLikelyVpn: false }]}
        adaptersLoaded={true}
        loadingAdapters={false}
        saving={false}
        onToggle={vi.fn()}
        onSelectAdapter={vi.fn()}
        onRefresh={vi.fn()}
      />,
    )
    expect(html).toContain('role="combobox"')
    expect(html).toContain('>wgpia0 (Disconnected — torrents blocked)<')
    expect(html).toContain('aria-label="Refresh network adapters"')

    expect(
      buildAdapterOptions({
        selected: 'wgpia0',
        adapters: [{ name: 'Ethernet', ips: ['192.168.1.42'], isLikelyVpn: false }],
        adaptersLoaded: true,
      }),
    ).toEqual([
      { value: 'wgpia0', label: 'wgpia0 (Disconnected — torrents blocked)' },
      { value: 'Ethernet', label: 'Ethernet — 192.168.1.42' },
    ])
  })

  it('shows locked environment variable notice when NIMBUS_TORRENT_BIND is active', () => {
    const status: TorrentBindStatus = {
      enabled: false,
      savedAdapter: null,
      envOverride: 'wgpia0',
      effectiveAdapter: 'wgpia0',
    }
    const html = renderToStaticMarkup(
      <TorrentBindControls
        status={status}
        adapters={SAMPLE_ADAPTERS}
        adaptersLoaded={true}
        loadingAdapters={false}
        saving={false}
        onToggle={vi.fn()}
        onSelectAdapter={vi.fn()}
        onRefresh={vi.fn()}
      />,
    )
    expect(html).toContain('Locked by NIMBUS_TORRENT_BIND')
    expect(html).toContain('wgpia0 — 10.126.4.145 (VPN)')
    expect(html).not.toContain('aria-label="Torrent network adapter"')
  })

  describe('with no adapter to bind to', () => {
    const render = (enabled: boolean, savedAdapter: string | null, adapters: NetworkAdapter[], adaptersLoaded: boolean) =>
      renderToStaticMarkup(
        <TorrentBindControls
          status={{ enabled, savedAdapter, envOverride: null, effectiveAdapter: enabled ? savedAdapter : null }}
          adapters={adapters}
          adaptersLoaded={adaptersLoaded}
          loadingAdapters={!adaptersLoaded}
          saving={false}
          onToggle={vi.fn()}
          onSelectAdapter={vi.fn()}
          onRefresh={vi.fn()}
        />,
      )
    const switchOff = /<input[^>]*disabled=""/

    it('cannot be turned on until an adapter is known', () => {
      expect(render(false, null, [], false)).toMatch(switchOff)
      const none = render(false, null, [], true)
      expect(none).toMatch(switchOff)
      expect(none).toContain('aria-label="Refresh network adapters"')
      expect(render(false, null, SAMPLE_ADAPTERS, true)).not.toMatch(switchOff)
      expect(render(false, 'wgpia0', [], true)).not.toMatch(switchOff)
    })

    it('says torrents are blocked when an older version saved it on, and can still be turned off', () => {
      const html = render(true, null, SAMPLE_ADAPTERS, true)
      expect(html).toContain('Torrents are blocked until you choose an adapter.')
      expect(html).not.toMatch(switchOff)
    })
  })
})
