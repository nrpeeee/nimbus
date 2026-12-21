import { useEffect, useState } from 'react'
import { api } from './api'
import type { DetailsView, MediaType } from './types'

/**
 * Title details kept in memory for this session, shared by the hero, Continue Watching cards and anything else that
 * shows artwork for a title it did not open. The core already caches metadata on disk; this layer only lets a
 * component that has seen a title before draw on its first frame, and joins concurrent requests for the same title.
 */
const TTL_MS = 15 * 60_000
const MAX_DETAILS = 200
const done = new Map<string, { at: number; value: DetailsView }>()
const pending = new Map<string, Promise<DetailsView>>()

type Ref = { mediaType: MediaType; id: string; providerId?: string | null }

export const detailsKey = (t: Ref) => `${t.providerId ?? ''}|${t.mediaType}|${t.id}`

/** Details already in memory and still fresh, without asking for them. */
export function peekDetails(t: Ref): DetailsView | undefined {
  const hit = done.get(detailsKey(t))
  return hit && Date.now() - hit.at < TTL_MS ? hit.value : undefined
}

/** Forget cached details for one title, or for every title (after the library or profile changes). */
export function invalidateDetails(t?: Ref) {
  if (!t) {
    done.clear()
    pending.clear() // an answer already on its way belongs to the old library or profile: it won't be stored
    return
  }
  const key = detailsKey(t)
  done.delete(key)
  pending.delete(key)
}

export function getDetails(t: Ref): Promise<DetailsView> {
  const key = detailsKey(t)
  const cached = peekDetails(t)
  if (cached) return Promise.resolve(cached)
  const inflight = pending.get(key)
  if (inflight) return inflight
  const p: Promise<DetailsView> = api
    .details(t.mediaType, t.id, t.providerId)
    .then((value) => {
      if (pending.get(key) !== p) return value // invalidated while in flight
      done.delete(key) // re-insert so the oldest entry is the first key
      done.set(key, { at: Date.now(), value })
      while (done.size > MAX_DETAILS) done.delete(done.keys().next().value!)
      return value
    })
    .finally(() => {
      if (pending.get(key) === p) pending.delete(key)
    })
  pending.set(key, p)
  return p
}

/**
 * Details for a title, or undefined while they load or if they fail (callers fall back to what the summary has).
 * `settled` turns true once there is an answer either way, so a caller can wait before choosing an image.
 */
export function useDetails(t: Ref | null | undefined): { data: DetailsView | undefined; settled: boolean } {
  const key = t ? detailsKey(t) : ''
  const [state, setState] = useState<{ key: string; data?: DetailsView; settled: boolean }>(() => {
    const data = t ? peekDetails(t) : undefined
    return { key, data, settled: !t || !!data }
  })
  useEffect(() => {
    if (!t) return setState({ key, settled: true })
    const now = peekDetails(t)
    if (now) return setState({ key, data: now, settled: true })
    setState({ key, settled: false })
    let live = true
    getDetails(t).then(
      (data) => live && setState({ key, data, settled: true }),
      () => live && setState({ key, settled: true }),
    )
    return () => {
      live = false
    }
    // The key captures everything about `t` that matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key])
  // Between a key change and the effect, report the new title as unsettled rather than the old title's details.
  if (state.key !== key) {
    const data = t ? peekDetails(t) : undefined
    return { data, settled: !t || !!data }
  }
  return { data: state.data, settled: state.settled }
}
