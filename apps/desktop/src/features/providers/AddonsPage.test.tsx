import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import { LoadProblem, UnencryptedNotice } from './AddonsPage'
import type { AppError, ProviderInfo } from '../../services/types'

const addon = (protocol: 'stremio' | 'jellyfin', problem: AppError | null): ProviderInfo => ({
  manifest: { id: 'a', version: '1', name: 'Mine', protocol, types: [], resources: [], catalogs: [], expiringUrls: false, requiresAuth: false },
  manifestUrl: 'http://192.168.1.5:7000/manifest.json',
  trust: 'local',
  enabled: true,
  health: { requests: 0, failures: 0 },
  problem,
})

const html = (p: ProviderInfo) =>
  renderToStaticMarkup(<LoadProblem p={p} busy={false} onAllow={vi.fn()} onRetry={vi.fn()} onReconnect={vi.fn()} onRemove={vi.fn()} />)

describe('LoadProblem', () => {
  it('shows nothing for an extension that works', () => {
    expect(html(addon('stremio', null))).toBe('')
  })

  it('offers to allow the exact address of a blocked local extension', () => {
    const out = html(addon('stremio', { code: 'localNeedsApproval', message: 'blocked', host: '192.168.1.5:7000' }))
    expect(out).toContain('Allow 192.168.1.5:7000')
    expect(out).toContain('Remove')
    expect(out).not.toContain('Reconnect')
  })

  it('offers Reconnect only for a Jellyfin server, with the reason', () => {
    const problem: AppError = { code: 'notFound', message: 'Its saved sign-in is missing' }
    const jellyfin = html(addon('jellyfin', problem))
    expect(jellyfin).toContain('Its saved sign-in is missing')
    expect(jellyfin).toContain('Reconnect')
    expect(jellyfin).toContain('Try again')
    expect(html(addon('stremio', problem))).not.toContain('Reconnect')
  })
})

describe('UnencryptedNotice', () => {
  it('says that nothing was sent and leaves the choice to the user', () => {
    const out = renderToStaticMarkup(<UnencryptedNotice message="This address isn&#39;t encrypted." busy={false} onContinue={vi.fn()} onCancel={vi.fn()} />)
    expect(out).toContain('Nothing has been sent yet.')
    expect(out).toContain('Send anyway')
    expect(out.indexOf('Don&#x27;t send')).toBeLessThan(out.indexOf('Send anyway'))
  })
})
