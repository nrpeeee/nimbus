import { useEffect, useMemo, useRef, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { AppError, MediaSummary } from '../../services/types'
import { useAsync } from '../../app/state'
import { typeLabel } from '../../services/format'
import { Empty, ErrorNotice, isWide, PosterCard, SkeletonGrid, Spinner } from '../../components/ui'
import { Link } from 'react-router-dom'

export function DiscoverPage() {
  const [params, setParams] = useSearchParams()
  const catalogs = useAsync(() => api.discoverCatalogs(), [])
  const list = catalogs.data ?? []

  const key = (p: string, c: string, t: string) => `${p}|${c}|${t}`
  const selectedKey = useMemo(() => {
    const p = params.get('provider'), c = params.get('catalog'), t = params.get('type')
    if (p && c && t && list.some((x) => key(x.providerId, x.catalog.id, x.catalog.mediaType) === key(p, c, t))) return key(p, c, t)
    const first = list[0]
    return first ? key(first.providerId, first.catalog.id, first.catalog.mediaType) : null
  }, [params, list])
  const selected = list.find((x) => key(x.providerId, x.catalog.id, x.catalog.mediaType) === selectedKey)
  const genre = params.get('genre') ?? (selected?.catalog.genreRequired ? selected.catalog.genres[0] : null)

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
      const page = await api.catalogPage({ providerId: selected.providerId, catalogId: selected.catalog.id, mediaType: selected.catalog.mediaType, genre, skip })
      if (seq !== reqSeq.current) return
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
    load(0)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedKey, genre])

  const update = (patch: Record<string, string | null>) => {
    const next = new URLSearchParams(params)
    for (const [k, v] of Object.entries(patch)) v == null ? next.delete(k) : next.set(k, v)
    setParams(next, { replace: true })
  }

  if (catalogs.loading)
    return (
      <>
        <div className="page-head"><div><h1>Discover</h1><p>Browse every catalog your add-ons provide.</p></div></div>
        <SkeletonGrid />
      </>
    )
  if (catalogs.error) return <ErrorNotice error={catalogs.error} onRetry={catalogs.reload} />
  if (list.length === 0)
    return (
      <>
        <div className="page-head"><div><h1>Discover</h1><p>Browse every catalog your add-ons provide.</p></div></div>
        <Empty title="No catalogs yet" action={<Link className="btn primary" to="/addons">Add an add-on</Link>}>Install an add-on that provides catalogs to browse here.</Empty>
      </>
    )

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Discover</h1>
          <p>Browse every catalog your add-ons provide.</p>
        </div>
      </div>
      <div className="filters">
        <select
          className="input"
          aria-label="Catalog"
          value={selectedKey ?? ''}
          onChange={(e) => {
            const [p, c, t] = e.target.value.split('|')
            update({ provider: p ?? null, catalog: c ?? null, type: t ?? null, genre: null })
          }}
        >
          {list.map((x) => (
            <option key={key(x.providerId, x.catalog.id, x.catalog.mediaType)} value={key(x.providerId, x.catalog.id, x.catalog.mediaType)}>
              {x.catalog.name} · {typeLabel(x.catalog.mediaType, true)} — {x.providerName}
            </option>
          ))}
        </select>
      </div>
      {selected && selected.catalog.genres.length > 0 && (
        <div className="genre-chips" role="group" aria-label="Genre">
          {!selected.catalog.genreRequired && (
            <button className={`chip${!genre ? ' selected' : ''}`} onClick={() => update({ genre: null })}>All</button>
          )}
          {selected.catalog.genres.map((g) => (
            <button key={g} className={`chip${genre === g ? ' selected' : ''}`} onClick={() => update({ genre: g })}>{g}</button>
          ))}
        </div>
      )}
      {error && <ErrorNotice error={error} onRetry={() => load(0)} />}
      {!error && items.length === 0 && !loading && <Empty title="Nothing in this catalog">Try another genre or catalog.</Empty>}
      {loading && items.length === 0 ? (
        <SkeletonGrid />
      ) : (
        <div className={`grid${isWide(items) ? ' wide' : ''}`}>
          {items.map((m) => <PosterCard key={m.id} item={m} />)}
        </div>
      )}
      <div className="load-more">
        {loading ? items.length > 0 && <Spinner /> : hasMore && <button className="btn" onClick={() => load(items.length)}>Load more</button>}
      </div>
    </>
  )
}
