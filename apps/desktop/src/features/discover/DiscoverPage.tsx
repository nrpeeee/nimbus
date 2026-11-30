import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { AppError, MediaSummary } from '../../services/types'
import { useAsync } from '../../app/state'
import { typeLabel } from '../../services/format'
import { Empty, ErrorNotice, isWide, PosterCard, SkeletonGrid, Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'

const DECADES: [id: string, label: string, test: (y: number) => boolean][] = [
  ['2020s', '2020s', (y) => y >= 2020],
  ['2010s', '2010s', (y) => y >= 2010 && y < 2020],
  ['2000s', '2000s', (y) => y >= 2000 && y < 2010],
  ['1990s', '1990s', (y) => y >= 1990 && y < 2000],
  ['older', 'Before 1990', (y) => y < 1990],
]
const RATINGS = ['6', '7', '8'] as const

/** The first year in an add-on's release text ("2017", "2011–2019"). */
export function releaseYear(info?: string | null): number | null {
  const m = info?.match(/\b(18|19|20)\d{2}\b/)
  return m ? Number(m[0]) : null
}

/** Year and rating filters, applied to what the catalogs returned. Several decades can be on at once. */
export function passes(m: MediaSummary, decades: string[], minRating: number | null) {
  if (decades.length > 0) {
    const y = releaseYear(m.releaseInfo)
    if (y === null || !DECADES.some(([id, , test]) => decades.includes(id) && test(y))) return false
  }
  if (minRating !== null && !((m.rating ?? 0) >= minRating)) return false
  return true
}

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
  const picked = params.getAll('genre').filter((g) => selected?.catalog.genres.includes(g))
  // A catalog that can only be browsed by genre starts on its first one.
  const genres = picked.length > 0 ? picked : selected?.catalog.genreRequired && selected.catalog.genres[0] ? [selected.catalog.genres[0]] : []
  const genresKey = genres.join('|')
  const decades = params.getAll('year')
  const minRating = params.get('rating') ? Number(params.get('rating')) : null

  const [items, setItems] = useState<MediaSummary[]>([])
  // Each genre is its own list on the add-on's side: track how far into each one we are.
  const [cursor, setCursor] = useState<Record<string, { skip: number; more: boolean }>>({})
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<AppError | null>(null)

  // Only the newest request may change the list: a slow answer for an earlier catalog or genre is dropped.
  const reqSeq = useRef(0)
  const load = async (reset: boolean) => {
    if (!selected) return
    const seq = ++reqSeq.current
    setLoading(true)
    setError(null)
    const streams = genres.length > 0 ? genres : ['']
    const from = reset ? {} : cursor
    try {
      const pages = await Promise.all(
        streams
          .filter((g) => reset || from[g]?.more)
          .map(async (g) => {
            const skip = from[g]?.skip ?? 0
            const page = await api.catalogPage({ providerId: selected.providerId, catalogId: selected.catalog.id, mediaType: selected.catalog.mediaType, genre: g || null, skip })
            return [g, page, skip] as const
          }),
      )
      if (seq !== reqSeq.current) return
      setCursor((prev) => {
        const next = reset ? {} : { ...prev }
        for (const [g, page, skip] of pages) next[g] = { skip: skip + page.items.length, more: page.hasMore }
        return next
      })
      setItems((prev) => {
        const merged = [...(reset ? [] : prev), ...pages.flatMap(([, page]) => page.items)]
        const seen = new Set<string>()
        return merged.filter((m) => {
          const k = `${m.mediaType}/${m.id}`
          return seen.has(k) ? false : (seen.add(k), true)
        })
      })
    } catch (e) {
      if (seq === reqSeq.current) setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      if (seq === reqSeq.current) setLoading(false)
    }
  }

  useEffect(() => {
    setItems([])
    load(true)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedKey, genresKey])

  const update = (patch: Record<string, string | string[] | null>) => {
    const next = new URLSearchParams(params)
    for (const [k, v] of Object.entries(patch)) {
      next.delete(k)
      if (Array.isArray(v)) v.forEach((x) => next.append(k, x))
      else if (v != null) next.set(k, v)
    }
    setParams(next, { replace: true })
  }
  const toggle = (list: string[], v: string) => (list.includes(v) ? list.filter((x) => x !== v) : [...list, v])

  const head = (
    <div className="page-head">
      <div>
        <h1>Discover</h1>
        <p>Browse every catalog your add-ons provide. Pick several genres at once.</p>
      </div>
    </div>
  )
  if (catalogs.loading) return <>{head}<SkeletonGrid /></>
  if (catalogs.error) return <ErrorNotice error={catalogs.error} onRetry={catalogs.reload} />
  if (list.length === 0)
    return (
      <>
        {head}
        <Empty title="No catalogs yet" action={<Link className="btn pill primary" to="/addons">Add an add-on</Link>}>Install an add-on that provides catalogs to browse here.</Empty>
      </>
    )

  const shown = items.filter((m) => passes(m, decades, minRating))
  const hasMore = Object.values(cursor).some((c) => c.more)
  const filtered = picked.length > 0 || decades.length > 0 || minRating !== null

  return (
    <>
      {head}
      <div className="filter-bar" role="group" aria-label="Filters">
        <div className="filter-line">
          <span className="label" id="f-cat">Catalog</span>
          <div className="pill-row scroll" role="radiogroup" aria-labelledby="f-cat">
            {list.map((x) => {
              const k = key(x.providerId, x.catalog.id, x.catalog.mediaType)
              const on = k === selectedKey
              return (
                <button
                  key={k}
                  role="radio"
                  aria-checked={on}
                  className={`chip${on ? ' selected' : ''}`}
                  title={x.providerName}
                  onClick={() => update({ provider: x.providerId, catalog: x.catalog.id, type: x.catalog.mediaType, genre: null })}
                >
                  {x.catalog.name} · {typeLabel(x.catalog.mediaType, true)}
                </button>
              )
            })}
          </div>
        </div>
        {selected && selected.catalog.genres.length > 0 && (
          <div className="filter-line">
            <span className="label" id="f-genre">Genres</span>
            <div className="pill-row" role="group" aria-labelledby="f-genre">
              {!selected.catalog.genreRequired && (
                <button className={`chip${picked.length === 0 ? ' selected' : ''}`} aria-pressed={picked.length === 0} onClick={() => update({ genre: null })}>All</button>
              )}
              {selected.catalog.genres.map((g) => {
                const on = genres.includes(g)
                return (
                  <button
                    key={g}
                    className={`chip${on ? ' selected' : ''}`}
                    aria-pressed={on}
                    onClick={() => {
                      const next = toggle(genres, g)
                      // A genre-only catalog always keeps one genre on.
                      if (next.length === 0 && selected.catalog.genreRequired) return
                      update({ genre: next })
                    }}
                  >
                    {on && <Icon.Check />}{g}
                  </button>
                )
              })}
            </div>
          </div>
        )}
        <div className="filter-line">
          <span className="label">Narrow</span>
          <div className="filter-split">
            <div className="pill-row" role="group" aria-label="Release year">
              <span className="label" aria-hidden="true">Released</span>
              {DECADES.map(([id, label]) => (
                <button key={id} className={`chip${decades.includes(id) ? ' selected' : ''}`} aria-pressed={decades.includes(id)} onClick={() => update({ year: toggle(decades, id) })}>{label}</button>
              ))}
            </div>
            <div className="pill-row" role="radiogroup" aria-label="Minimum rating">
              <span className="label" aria-hidden="true">Rating</span>
              {RATINGS.map((r) => {
                const on = minRating === Number(r)
                return (
                  <button key={r} role="radio" aria-checked={on} className={`chip${on ? ' selected' : ''}`} onClick={() => update({ rating: on ? null : r })}>★ {r}+</button>
                )
              })}
            </div>
          </div>
        </div>
      </div>
      {filtered && (
        <div className="filter-summary">
          <span>{shown.length} title{shown.length === 1 ? '' : 's'}{items.length > shown.length ? ` of ${items.length} loaded` : ''}</span>
          <button className="btn ghost sm" onClick={() => update({ genre: null, year: null, rating: null })}>Clear filters</button>
        </div>
      )}
      {error && <ErrorNotice error={error} onRetry={() => load(true)} />}
      {!error && shown.length === 0 && !loading && (
        <Empty title={items.length > 0 ? 'Nothing matches these filters' : 'Nothing in this catalog'}>
          {items.length > 0 && hasMore ? 'Load more titles, or loosen the year or rating.' : 'Try another genre or catalog.'}
        </Empty>
      )}
      {loading && items.length === 0 ? (
        <SkeletonGrid />
      ) : (
        <div className={`grid${isWide(shown) ? ' wide' : ''}`}>
          {shown.map((m) => <PosterCard key={`${m.mediaType}/${m.id}`} item={m} />)}
        </div>
      )}
      <div className="load-more">
        {loading ? items.length > 0 && <Spinner /> : hasMore && <button className="btn pill" onClick={() => load(false)}>Load more</button>}
      </div>
    </>
  )
}
