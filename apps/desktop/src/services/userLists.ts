import { useSyncExternalStore } from 'react'
import { api } from './api'
import type { MediaSummary } from './types'

/**
 * Things the core doesn't store yet, kept per profile in the core (in the profile's own database, behind its PIN): your own star ratings, named collections,
 * featured titles you skipped on Home. Everything the core does store (saved titles,
 * progress, history) still comes from the API; this only adds to it.
 */
export interface RatedTitle { stars: number; at: number; summary: MediaSummary }
export interface Collection { id: string; name: string; items: MediaSummary[] }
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
/** Moves on with every profile change, so a slow load or save for the profile left behind is dropped. */
let epoch = 0

/** Where these lived before the core kept them (this browser only, readable without the profile's PIN). */
const legacyKey = (p: string) => `nimbus.lists.${p}`

function parse(raw: unknown): UserLists {
  const v = (raw && typeof raw === 'object' ? raw : {}) as Partial<UserLists>
  return {
    ratings: v.ratings ?? {},
    collections: Array.isArray(v.collections) ? v.collections : [],
    skipped: v.skipped ?? {},
  }
}

function readLegacy(p: string): UserLists | null {
  try {
    const raw = localStorage.getItem(legacyKey(p))
    return raw ? parse(JSON.parse(raw)) : null
  } catch {
    return null
  }
}

function dropLegacy(p: string) {
  try {
    localStorage.removeItem(legacyKey(p))
  } catch {
    /* storage unavailable */
  }
}

function notify() {
  listeners.forEach((l) => l())
}

/** Saved at once through the core, into the active profile's own database (so its PIN protects them). A change is a
 * click, not a stream, so there is nothing to batch, and nothing waits around to land in the wrong profile after a switch. */
function save() {
  api.userListsSet(state).catch((e) => console.warn('lists not saved', e))
}

function commit(next: UserLists) {
  state = next
  notify()
  save()
}

async function loadFor(p: string, mine: number) {
  try {
    const stored = await api.userListsGet()
    if (mine !== epoch) return
    if (stored) {
      state = parse(stored)
      dropLegacy(p)
    } else {
      // First run since they moved to the core: bring over what this browser kept, then forget that copy.
      const old = readLegacy(p)
      if (old) {
        state = old
        await api.userListsSet(old)
        dropLegacy(p)
      }
    }
    if (mine === epoch) notify()
  } catch (e) {
    console.warn('lists not loaded', e)
  }
}

/** Called when the active profile is known or changes. */
export function setListsProfile(id: string | null | undefined) {
  const p = id || 'default'
  if (p === profile && epoch > 0) return
  profile = p
  epoch += 1
  state = EMPTY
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
  commit({ ...state, ratings })
}

export function skipFeatured(m: MediaSummary) {
  commit({ ...state, skipped: { ...state.skipped, [titleKey(m)]: Date.now() } })
}

export function isSkipped(lists: UserLists, m: Pick<MediaSummary, 'mediaType' | 'id'>) {
  const at = lists.skipped[titleKey(m)]
  return at !== undefined && Date.now() - at < SKIP_FOR_MS
}

export function createCollection(name: string): string {
  const id = `c${Date.now().toString(36)}`
  commit({ ...state, collections: [...state.collections, { id, name: name.trim() || 'Untitled', items: [] }] })
  return id
}

export function deleteCollection(id: string) {
  commit({ ...state, collections: state.collections.filter((c) => c.id !== id) })
}

export function toggleInCollection(id: string, m: MediaSummary) {
  const k = titleKey(m)
  commit({
    ...state,
    collections: state.collections.map((c) =>
      c.id !== id ? c : { ...c, items: c.items.some((x) => titleKey(x) === k) ? c.items.filter((x) => titleKey(x) !== k) : [slim(m), ...c.items] },
    ),
  })
}
