import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { AppError, MediaSummary, MediaType } from '../../services/types'
import { useAsync } from '../../app/state'
import { typeLabel } from '../../services/format'
import { Empty, ErrorNotice, isWide, SkeletonGrid, Spinner } from '../../components/ui'
import { applyFilters, FilterBar, isFiltered, type Filters } from '../../components/FilterBar'
import { Bento, PosterTile } from '../../components/Cards'

export { releaseYear } from '../../components/FilterBar'

const TITLES: Record<string, [string, string]> = {
  all: ['Discover', 'Browse every catalog your add-ons provide.'],
  movie: ['Movies', 'Every movie catalog from your add-ons.'],
  series: ['Series', 'Every series catalog from your add-ons.'],
}

/** Discover, or the Movies / Series pages (`only`), which show just that kind of catalog. */
export function DiscoverPage({ only }: { only?: MediaType } = {}) {
  const [params, setParams] = useSearchParams()
  const catalogs = useAsync(() => api.discoverCatalogs(), [])
  const list = useMemo(() => (catalogs.data ?? []).filter((x) => !only || x.catalog.mediaType === only), [catalogs.data, only])

  const key = (p: string, c: string, t: string) => `${p}|${c}|${t}`
  const selectedKey = useMemo(() => {
    const p = params.get('provider'), c = params.get('catalog'), t = params.get('type')
    if (p && c && t && list.some((x) => key(x.providerId, x.catalog.id, x.catalog.mediaType) === key(p, c, t))) return key(p, c, t)
    // A link that names only a kind (`?type=movie`) opens that kind's first catalog.
    const first = list.find((x) => !t || x.catalog.mediaType === t) ?? list[0]
    return first ? key(first.providerId, first.catalog.id, first.catalog.mediaType) : null
  }, [params, list])
  const selected = list.find((x) => key(x.providerId, x.catalog.id, x.catalog.mediaType) === selectedKey)
  // What's already in the library, so every card's + shows the right state without asking per title.
  const lib = useAsync(() => api.library().catch(() => null), [])
  const saved = useMemo(() => (lib.data ? new Set(lib.data.favorites.map((m) => m.id)) : undefined), [lib.data])

  // Filters live in the address, so Back and links keep them.
  const qs = params.toString()
  const filters: Filters = useMemo(() => {
    const rating = params.get('rating')
    return {
      text: params.get('q') ?? '',
      year: params.get('year'),
      genres: params.getAll('genre').filter((g) => selected?.catalog.genres.includes(g)),
      rating: rating ? Number(rating) : null,
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [qs, selected])
  // A catalog that can only be browsed by genre starts on its first one.
  const genres = filters.genres.length > 0 ? filters.genres : selected?.catalog.genreRequired && selected.catalog.genres[0] ? [selected.catalog.genres[0]] : []
  const genresKey = genres.join('|')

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

  const apply = (f: Filters) => {
    const next = new URLSearchParams()
    for (const k of ['provider', 'catalog', 'type']) {
      const v = params.get(k)
      if (v) next.set(k, v)
    }
    if (f.text.trim()) next.set('q', f.text.trim())
    if (f.year) next.set('year', f.year)
    if (f.rating !== null) next.set('rating', String(f.rating))
    f.genres.forEach((g) => next.append('genre', g))
    setParams(next, { replace: true })
  }
  const pickCatalog = (p: string, c: string, t: string) => {
    const next = new URLSearchParams(params)
    next.set('provider', p)
    next.set('catalog', c)
    next.set('type', t)
    next.delete('genre')
    setParams(next, { replace: true })
  }

  const [title, about] = TITLES[only ?? 'all']!
  const head = (
    <div className="page-head">
      <div>
        <h1>{title}</h1>
        <p>{about}</p>
      </div>
    </div>
  )
  if (catalogs.loading) return <>{head}<SkeletonGrid /></>
  if (catalogs.error) return <ErrorNotice error={catalogs.error} onRetry={catalogs.reload} />
  if (list.length === 0)
    return (
      <>
        {head}
        <Empty title={only ? `No ${typeLabel(only, true).toLowerCase()} catalogs yet` : 'No catalogs yet'} action={<Link className="btn pill primary" to="/addons">Add an add-on</Link>}>
          Install an add-on that provides catalogs to browse here.
        </Empty>
      </>
    )

  const shown = applyFilters(items, filters, false)
  const hasMore = Object.values(cursor).some((c) => c.more)
  const bento = shown.length >= 8 ? shown.slice(0, 4) : []
  const rest = bento.length ? shown.slice(4) : shown

  return (
    <>
      {head}
      <FilterBar
        value={filters}
        onApply={apply}
        genres={selected?.catalog.genres ?? []}
        placeholder="Search"
        catalog={{
          value: selectedKey ?? '',
          onChange: (v) => {
            const [p, c, t] = v.split('|')
            if (p && c && t) pickCatalog(p, c, t)
          },
          // Name the add-on only where two catalogs would otherwise read the same.
          options: list.map((x) => {
            const base = only ? x.catalog.name : `${x.catalog.name} · ${typeLabel(x.catalog.mediaType, true)}`
            const twin = list.filter((y) => y.catalog.name === x.catalog.name && (only || y.catalog.mediaType === x.catalog.mediaType)).length > 1
            return { value: key(x.providerId, x.catalog.id, x.catalog.mediaType), label: twin ? `${base} (${x.providerName})` : base }
          }),
        }}
      />
      {isFiltered(filters) && (
        <div className="filter-summary">
          <span>{shown.length} title{shown.length === 1 ? '' : 's'}{items.length > shown.length ? ` of ${items.length} loaded` : ''}</span>
          <button className="btn ghost sm pill" onClick={() => apply({ text: '', year: null, genres: [], rating: null })}>Clear filters</button>
        </div>
      )}
      {error && <ErrorNotice error={error} onRetry={() => load(true)} />}
      {!error && shown.length === 0 && !loading && (
        <Empty title={items.length > 0 ? 'Nothing matches these filters' : 'Nothing in this catalog'}>
          {items.length > 0 && hasMore ? 'Load more titles, or loosen the filters.' : 'Try another genre or catalog.'}
        </Empty>
      )}
      {loading && items.length === 0 ? (
        <SkeletonGrid />
      ) : (
        <>
          {bento.length > 0 && <Bento items={bento} saved={saved} />}
          <div className={`tile-grid${isWide(rest) ? ' wide' : ''}`}>
            {rest.map((m) => <PosterTile key={`${m.mediaType}/${m.id}`} item={m} saved={saved?.has(m.id)} />)}
          </div>
        </>
      )}
      <div className="load-more">
        {loading ? items.length > 0 && <Spinner /> : hasMore && <button className="btn pill" onClick={() => load(false)}>Load more</button>}
      </div>
    </>
  )
}
