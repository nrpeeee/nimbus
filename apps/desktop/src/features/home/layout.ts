import type { CatalogRow } from '../../services/types'

/** Stable identity of a home row, the same on every launch. */
export const rowKey = (r: Pick<CatalogRow, 'providerId' | 'mediaType' | 'catalogId'>) => `${r.providerId}/${r.mediaType}/${r.catalogId}`

/**
 * Put rows in the user's order and split off the hidden ones. Rows the saved order doesn't mention (a new
 * add-on, say) keep their usual order and come after the ones that are listed.
 */
export function arrangeRows<T extends Pick<CatalogRow, 'providerId' | 'mediaType' | 'catalogId'>>(rows: T[], order: string[], hidden: string[]) {
  const pos = new Map(order.map((k, i) => [k, i]))
  const ordered = rows
    .map((r, i) => ({ r, at: pos.get(rowKey(r)) ?? order.length + i }))
    .sort((a, b) => a.at - b.at)
    .map((x) => x.r)
  const gone = new Set(hidden)
  return { shown: ordered.filter((r) => !gone.has(rowKey(r))), hidden: ordered.filter((r) => gone.has(rowKey(r))), all: ordered }
}

/** Swap the row at `from` (in the full ordered list) with its neighbour; returns the new full order of keys. */
export function moveRow(keys: string[], key: string, by: -1 | 1): string[] {
  const i = keys.indexOf(key)
  const j = i + by
  if (i < 0 || j < 0 || j >= keys.length) return keys
  const out = keys.slice()
  ;[out[i], out[j]] = [out[j], out[i]]
  return out
}
