import type { ProviderInfo } from '../../services/types'

/** Marks the file as a Nimbus add-on list, so a random pasted JSON isn't mistaken for one. */
export const BACKUP_FORMAT = 'nimbus-addons'
const MAX_ENTRIES = 200
const MAX_URL_LENGTH = 2048

export interface BackupEntry {
  url: string
  enabled: boolean
}

export type ParsedBackup = { ok: true; entries: BackupEntry[] } | { ok: false; error: string }

/** The installed add-ons, in priority order, as text to keep. The links can contain private tokens. */
export function buildBackup(providers: Pick<ProviderInfo, 'manifestUrl' | 'enabled'>[]): string {
  const addons: BackupEntry[] = providers.map((p) => ({ url: p.manifestUrl, enabled: p.enabled }))
  return JSON.stringify({ format: BACKUP_FORMAT, version: 1, addons }, null, 2)
}

const isInstallable = (u: string) => /^(https?|stremio):\/\/\S+$/i.test(u)

/**
 * Read a backup back. Accepts the object `buildBackup` writes, or just a list of links (one per line
 * also works), and drops duplicates while keeping the first occurrence's order.
 */
export function parseBackup(text: string): ParsedBackup {
  const trimmed = text.trim()
  if (!trimmed) return { ok: false, error: 'Paste a backup first.' }

  let raw: unknown
  if (trimmed.startsWith('{') || trimmed.startsWith('[')) {
    try {
      raw = JSON.parse(trimmed)
    } catch {
      return { ok: false, error: "That doesn't look like a complete backup (it isn't valid JSON)." }
    }
  } else {
    raw = trimmed.split(/\r?\n/).map((l) => l.trim()).filter(Boolean)
  }

  let items: unknown[]
  if (Array.isArray(raw)) {
    items = raw
  } else if (raw && typeof raw === 'object' && (raw as { format?: unknown }).format === BACKUP_FORMAT && Array.isArray((raw as { addons?: unknown }).addons)) {
    items = (raw as { addons: unknown[] }).addons
  } else {
    return { ok: false, error: "That isn't a Nimbus add-on backup." }
  }
  if (items.length > MAX_ENTRIES) return { ok: false, error: `That backup lists ${items.length} add-ons; the limit is ${MAX_ENTRIES}.` }

  const seen = new Set<string>()
  const entries: BackupEntry[] = []
  for (const item of items) {
    const url = typeof item === 'string' ? item : item && typeof item === 'object' ? (item as { url?: unknown }).url : undefined
    if (typeof url !== 'string') continue
    const clean = url.trim()
    if (!clean || clean.length > MAX_URL_LENGTH || !isInstallable(clean) || seen.has(clean)) continue
    seen.add(clean)
    const enabled = typeof item === 'object' && item !== null ? (item as { enabled?: unknown }).enabled !== false : true
    entries.push({ url: clean, enabled })
  }
  if (entries.length === 0) return { ok: false, error: 'No add-on links were found in that backup.' }
  return { ok: true, entries }
}
