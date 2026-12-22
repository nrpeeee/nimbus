/** Swap the row at `from` (in the full ordered list) with its neighbor; returns the new full order of keys. */
export function moveRow(keys: string[], key: string, by: -1 | 1): string[] {
  const i = keys.indexOf(key)
  const j = i + by
  if (i < 0 || j < 0 || j >= keys.length) return keys
  const out = keys.slice()
  const a = out[i]
  const b = out[j]
  if (a === undefined || b === undefined) return keys
  out[i] = b
  out[j] = a
  return out
}

/**
 * The titles the Home hero rotates through: the top title of each row first (so the hero samples every catalog the
 * user keeps on Home), then the next titles of the first row, up to `max`, each title once.
 */
export function pickFeatured<T extends { id: string; mediaType: string }>(rows: { items: T[] }[], max = 5): T[] {
  const out: T[] = []
  const seen = new Set<string>()
  const add = (t: T | undefined) => {
    if (!t || out.length >= max) return
    const k = `${t.mediaType}/${t.id}`
    if (seen.has(k)) return
    seen.add(k)
    out.push(t)
  }
  rows.forEach((r) => add(r.items[0]))
  const first = rows.find((r) => r.items.length > 0)
  first?.items.slice(1).forEach(add)
  return out
}
