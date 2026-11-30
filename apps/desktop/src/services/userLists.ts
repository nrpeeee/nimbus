import { useSyncExternalStore } from 'react'
import type { MediaSummary } from './types'

/**
 * Things the core doesn't store yet, kept per profile on this device: your own star ratings, named collections,
 * featured titles you skipped on Home, and how trailer previews behave. Everything the core does store (saved titles,
 * progress, history) still comes from the API; this only adds to it.
 */
export interface RatedTitle { stars: number; at: number; summary: MediaSummary }
export interface Collection { id: string; name: string; items: MediaSummary[] }
export interface UserLists {
  ratings: Record<string, RatedTitle>
  collections: Collection[]
  /** Featured titles skipped on Home, with when, so they come back after a while. */
  skipped: Record<string, number>
  previews: { autoplay: boolean; muted: boolean }
}

const EMPTY: UserLists = { ratings: {}, collections: [], skipped: {}, previews: { autoplay: false, muted: true } }
const SKIP_FOR_MS = 7 * 24 * 3600_000

export const titleKey = (t: Pick<MediaSummary, 'mediaType' | 'id'>) => `${t.mediaType}/${t.id}`

let profile = 'default'
let state: UserLists = load(profile)
const listeners = new Set<() => void>()

function storageKey(p: string) {
  return `nimbus.lists.${p}`
}

function load(p: string): UserLists {
  try {
    const raw = localStorage.getItem(storageKey(p))
    if (!raw) return EMPTY
    const v = JSON.parse(raw) as Partial<UserLists>
    return {
      ratings: v.ratings ?? {},
      collections: Array.isArray(v.collections) ? v.collections : [],
      skipped: v.skipped ?? {},
      previews: { ...EMPTY.previews, ...(v.previews ?? {}) },
    }
  } catch {
    return EMPTY
  }
}

function commit(next: UserLists) {
  state = next
  try {
    localStorage.setItem(storageKey(profile), JSON.stringify(next))
  } catch {
    /* storage full or unavailable: keep it for this session */
  }
  listeners.forEach((l) => l())
}

/** Called when the active profile is known or changes. */
export function setListsProfile(id: string | null | undefined) {
  const p = id || 'default'
  if (p === profile) return
  profile = p
  state = load(p)
  listeners.forEach((l) => l())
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

export function setPreviews(patch: Partial<UserLists['previews']>) {
  commit({ ...state, previews: { ...state.previews, ...patch } })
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
