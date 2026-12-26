import { useEffect, useMemo, useRef, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { AppError, DiscoverCatalog, MediaSummary, MediaType } from '../../services/types'
import { isLiveType } from '../../services/format'
import { addTitles } from '../../services/titleIndex'

export const catalogKey = (x: Pick<DiscoverCatalog, 'providerId'> & { catalog: { id: string; mediaType: MediaType } }) =>
  `${x.providerId}|${x.catalog.id}|${x.catalog.mediaType}`

/** Whether a catalog advertises server-side genre filtering in its manifest. */
export const supportsServerGenre = (x: DiscoverCatalog | undefined): boolean => (x?.catalog.genres.length ?? 0) > 0

/** Channels and live TV: what the Live page shows and Discover's "Live" filter means. */
export { isLiveType }

/**
 * Browse one add-on catalog at a time, with the choice kept in the address (`provider`, `catalog`, `type`, `genre`) so
 * links like Home's "See all" open it and back/forward step through choices. Pages load on demand.
 */
export function useCatalogBrowser(list: DiscoverCatalog[]) {
  const [params, setParams] = useSearchParams()

  const selectedKey = useMemo(() => {
    const p = params.get('provider'), c = params.get('catalog'), t = params.get('type')
    if (p && c && t) {
      const want = `${p}|${c}|${t}`
      if (list.some((x) => catalogKey(x) === want)) return want
    }
    const first = list[0]
    return first ? catalogKey(first) : null
  }, [params, list])
  const selected = list.find((x) => catalogKey(x) === selectedKey)
  const serverGenre = supportsServerGenre(selected)
  const paramCatalogMatches =
    selected != null &&
    (!params.get('provider') ||
      `${params.get('provider')}|${params.get('catalog')}|${params.get('type')}` === selectedKey)
  const rawGenre = paramCatalogMatches ? params.get('genre') : null
  const genre =
    rawGenre && (!serverGenre || selected!.catalog.genres.includes(rawGenre))
      ? rawGenre
      : selected?.catalog.genreRequired
        ? selected.catalog.genres[0] ?? null
        : null
  // Only forward `genre` to the provider when its manifest declares server-side genre support;
  // otherwise keep the loaded catalog intact and let the view filter items client-side.
  const requestGenre = serverGenre ? genre : null

  const [items, setItems] = useState<MediaSummary[]>([])
  const [hasMore, setHasMore] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<AppError | null>(null)

  // Only the newest request may change the list: a slow answer for an earlier catalog or genre is dropped.
  const reqSeq = useRef(0)
  const load = async (skip: number) => {
    if (!selected) return
    const seq = ++reqSeq.current
    setLoading(true)
    setError(null)
    try {
      const page = await api.catalogPage({
        providerId: selected.providerId,
        catalogId: selected.catalog.id,
        mediaType: selected.catalog.mediaType,
        genre: requestGenre,
        skip,
      })
      if (seq !== reqSeq.current) return
      addTitles(page.items)
      setItems((prev) => {
        const merged = skip === 0 ? page.items : [...prev, ...page.items]
        const seen = new Set<string>()
        return merged.filter((m) => {
          const k = `${m.mediaType}/${m.id}`
          return seen.has(k) ? false : (seen.add(k), true)
        })
      })
      setHasMore(page.hasMore)
    } catch (e) {
      if (seq === reqSeq.current) setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      if (seq === reqSeq.current) setLoading(false)
    }
  }

  useEffect(() => {
    setItems([])
    setHasMore(false)
    load(0)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedKey, requestGenre])

  /** Change the address's choices; null removes one. */
  const update = (patch: Record<string, string | null>) => {
    const next = new URLSearchParams(params)
    for (const [k, v] of Object.entries(patch)) v == null ? next.delete(k) : next.set(k, v)
    setParams(next, { replace: true })
  }

  const select = (x: DiscoverCatalog) =>
    update({ provider: x.providerId, catalog: x.catalog.id, type: x.catalog.mediaType, genre: null })

  const setGenre = (g: string | null) =>
    update(
      selected
        ? { provider: selected.providerId, catalog: selected.catalog.id, type: selected.catalog.mediaType, genre: g }
        : { genre: g },
    )

  return {
    params,
    update,
    selected,
    selectedKey,
    select,
    genre,
    supportsServerGenre: serverGenre,
    setGenre,
    items,
    hasMore,
    loading,
    error,
    reload: () => load(0),
    loadMore: () => load(items.length),
  }
}
