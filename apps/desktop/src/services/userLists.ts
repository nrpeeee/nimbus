import { useSyncExternalStore } from 'react'
import { api } from './api'
import type { CollectionView, MediaSummary, RatingView } from './types'

/**
 * Per-profile star ratings and named collections backed by the Rust core's
 * typed SQLite tables (`collections`, `collection_items`, `ratings`) with
 * tombstones and LWW sync. Featured-banner dismissals remain device-local.
 */
export interface RatedTitle {
  stars: number
  at: number
  summary: MediaSummary
}
export interface Collection {
  id: string
  name: string
  items: MediaSummary[]
}
export interface UserLists {
  ratings: Record<string, RatedTitle>
  collections: Collection[]
  /** Featured titles skipped on Home, with when, so they come back after a while. */
  skipped: Record<string, number>
}

const EMPTY: UserLists = { ratings: {}, collections: [], skipped: {} }
const SKIP_FOR_MS = 7 * 24 * 3600_000

export const titleKey = (t: Pick<MediaSummary, 'mediaType' | 'id'>) => `${t.mediaType}/${t.id}`

let profile = 'default'
let state: UserLists = EMPTY
const listeners = new Set<() => void>()
/** Moves on with every profile change, so a slow load for a profile left behind is dropped. */
let epoch = 0

const skippedKey = (p: string) => `nimbus.skipped.${p}`

function readSkipped(p: string): Record<string, number> {
  try {
    const raw = localStorage.getItem(skippedKey(p))
    if (!raw) return {}
    const parsed = JSON.parse(raw)
    return parsed && typeof parsed === 'object' ? (parsed as Record<string, number>) : {}
  } catch {
    return {}
  }
}

function writeSkipped(p: string, skipped: Record<string, number>) {
  try {
    localStorage.setItem(skippedKey(p), JSON.stringify(skipped))
  } catch {
    /* storage unavailable */
  }
}

function notify() {
  listeners.forEach((l) => l())
}

function mapRatings(rows: RatingView[]): Record<string, RatedTitle> {
  const out: Record<string, RatedTitle> = {}
  for (const r of rows) {
    const at = Date.parse(r.updatedAt)
    out[titleKey(r.media)] = {
      stars: r.stars,
      at: Number.isFinite(at) ? at : Date.now(),
      summary: r.media,
    }
  }
  return out
}

function mapCollections(rows: CollectionView[]): Collection[] {
  return rows.map((c) => ({ id: c.id, name: c.name, items: c.items }))
}

async function loadFor(p: string, mine: number) {
  try {
    const [cols, ratings] = await Promise.all([api.collectionsList(), api.ratingsList()])
    if (mine !== epoch) return
    state = {
      collections: mapCollections(cols),
      ratings: mapRatings(ratings),
      skipped: readSkipped(p),
    }
    notify()
  } catch (e) {
    console.warn('lists not loaded', e)
  }
}

/** Reload the active profile's collections and ratings from the core. */
export function refreshUserLists() {
  void loadFor(profile, epoch)
}

/** Called when the active profile is known or changes. */
export function setListsProfile(id: string | null | undefined) {
  const p = id || 'default'
  if (p === profile && epoch > 0) return
  profile = p
  epoch += 1
  state = { ratings: {}, collections: [], skipped: readSkipped(p) }
  notify()
  void loadFor(p, epoch)
}

const subscribe = (l: () => void) => {
  listeners.add(l)
  return () => listeners.delete(l)
}

export function useUserLists(): UserLists {
  return useSyncExternalStore(subscribe, () => state, () => state)
}

/** Sanitized copy, so a stored summary never carries a long description. */
const slim = (m: MediaSummary): MediaSummary => ({ ...m, description: null })

export function rateTitle(m: MediaSummary, stars: number | null) {
  const ratings = { ...state.ratings }
  if (stars === null) delete ratings[titleKey(m)]
  else ratings[titleKey(m)] = { stars, at: Date.now(), summary: slim(m) }
  state = { ...state, ratings }
  notify()
  void api.ratingSet(m.mediaType, m.id, stars, slim(m)).catch((e) => {
    console.warn('rating not saved', e)
    refreshUserLists()
  })
}

export function skipFeatured(m: MediaSummary) {
  const skipped = { ...state.skipped, [titleKey(m)]: Date.now() }
  state = { ...state, skipped }
  writeSkipped(profile, skipped)
  notify()
}

export function isSkipped(lists: UserLists, m: Pick<MediaSummary, 'mediaType' | 'id'>) {
  const at = lists.skipped[titleKey(m)]
  return at !== undefined && Date.now() - at < SKIP_FOR_MS
}

export async function createCollection(name: string): Promise<string> {
  const created = await api.collectionCreate(name.trim() || 'Untitled')
  state = { ...state, collections: [...state.collections, { id: created.id, name: created.name, items: created.items }] }
  notify()
  return created.id
}

export function deleteCollection(id: string) {
  state = { ...state, collections: state.collections.filter((c) => c.id !== id) }
  notify()
  void api.collectionDelete(id).catch((e) => {
    console.warn('collection not deleted', e)
    refreshUserLists()
  })
}

export function toggleInCollection(id: string, m: MediaSummary) {
  const k = titleKey(m)
  const s = slim(m)
  state = {
    ...state,
    collections: state.collections.map((c) =>
      c.id !== id
        ? c
        : {
            ...c,
            items: c.items.some((x) => titleKey(x) === k) ? c.items.filter((x) => titleKey(x) !== k) : [s, ...c.items],
          },
    ),
  }
  notify()
  void api.collectionToggleItem(id, m.mediaType, m.id, s).catch((e) => {
    console.warn('collection item not toggled', e)
    refreshUserLists()
  })
}
