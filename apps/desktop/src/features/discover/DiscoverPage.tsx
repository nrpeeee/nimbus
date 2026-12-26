import { useEffect, useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { api } from '../../services/api'
import type { DiscoverCatalog } from '../../services/types'
import { useAppEvents, useAsync } from '../../app/state'
import { Empty, ErrorNotice, PosterCard, listShape, type CardShape } from '../../components/ui'
import { BTN_GLASS_SM, BTN_PRIMARY_SM, PAGE_SUB, PAGE_TITLE, SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON } from '../../components/glass'
import { CatalogSelect, GenreSelect, LoadMore, filterItemsByGenre, isTimeWindowOptions, resolveGenreOptions } from './CatalogControls'
import { catalogKey, isLiveType, useCatalogBrowser } from './useCatalog'

type Kind = 'all' | 'movie' | 'series' | 'live'
const KINDS: { kind: Kind; label: string }[] = [
  { kind: 'all', label: 'All' },
  { kind: 'movie', label: 'Movies' },
  { kind: 'series', label: 'Series' },
  { kind: 'live', label: 'Live' },
]
const kindOf = (x: DiscoverCatalog): Kind =>
  isLiveType(x.catalog.mediaType) ? 'live' : x.catalog.mediaType === 'movie' || x.catalog.mediaType === 'series' ? x.catalog.mediaType : 'all'

/** Fixed-column responsive grid classes for Discover (5 columns on desktop, scaling down to 4/3/2). */
export const DISCOVER_GRID: Record<CardShape, string> = {
  poster: 'grid grid-cols-2 gap-x-4 gap-y-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5',
  square: 'grid grid-cols-2 gap-x-4 gap-y-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5',
  landscape: 'grid grid-cols-1 gap-4 sm:grid-cols-2 md:grid-cols-3 lg:grid-cols-4',
}

type Breakpoint = 'lg' | 'md' | 'sm' | 'base'

const BREAKPOINT_QUERIES: { bp: Exclude<Breakpoint, 'base'>; query: string }[] = [
  { bp: 'lg', query: '(min-width: 64rem)' },
  { bp: 'md', query: '(min-width: 48rem)' },
  { bp: 'sm', query: '(min-width: 40rem)' },
]

const COLS_BY_BP: Record<Breakpoint, { poster: number; landscape: number }> = {
  lg: { poster: 5, landscape: 4 },
  md: { poster: 4, landscape: 3 },
  sm: { poster: 3, landscape: 2 },
  base: { poster: 2, landscape: 1 },
}

function readBreakpoint(): Breakpoint {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return 'lg'
  for (const { bp, query } of BREAKPOINT_QUERIES) {
    if (window.matchMedia(query).matches) return bp
  }
  return 'base'
}

function useBreakpoint(): Breakpoint {
  const [bp, setBp] = useState<Breakpoint>(readBreakpoint)
  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return
    const mqls = BREAKPOINT_QUERIES.map((x) => window.matchMedia(x.query))
    const update = () => setBp(readBreakpoint())
    update()
    for (const mql of mqls) mql.addEventListener('change', update)
    return () => {
      for (const mql of mqls) mql.removeEventListener('change', update)
    }
  }, [])
  return bp
}

/**
 * While more pages are available (`hasMore`), trim the rendered slice to a multiple of `cols` so the bottom row stays
 * flush. Keep partial rows when the catalog has reached its end or fewer than one full row matches.
 */
export function sliceFlushRows<T>(items: T[], cols: number, hasMore: boolean): T[] {
  if (!hasMore || cols <= 1 || items.length < cols) return items
  const fullCount = Math.floor(items.length / cols) * cols
  return fullCount === items.length ? items : items.slice(0, fullCount)
}

function DiscoverSkeleton({ cols }: { cols: number }) {
  const count = Math.max(cols * 3, 6)
  return (
    <div>
      <span className="sr-only" role="status">
        Loading
      </span>
      <div className={DISCOVER_GRID.poster} aria-hidden="true">
        {Array.from({ length: count }, (_, i) => (
          <div key={i}>
            <div className="aspect-[2/3] rounded-xl bg-white/[0.05]" />
            <div className="mt-2 space-y-1.5 px-0.5">
              <div className="h-3.5 w-4/5 rounded-md bg-white/[0.05]" />
              <div className="h-3 w-1/2 rounded-md bg-white/[0.05]" />
            </div>
          </div>
        ))}
      </div>
    </div>
  )
}

function Header() {
  return (
    <div>
      <h1 className={PAGE_TITLE}>Discover</h1>
      <p className={PAGE_SUB}>Every catalog your extensions provide</p>
    </div>
  )
}

export function DiscoverPage() {
  const catalogs = useAsync(() => api.discoverCatalogs(), [])
  useAppEvents((e) => {
    if (e.kind === 'providersChanged') catalogs.reload()
  })
  const list = catalogs.data ?? []
  const b = useCatalogBrowser(list)
  const bp = useBreakpoint()

  // The type filter narrows the catalog list; with none chosen it follows the catalog being shown.
  const present = new Set(list.map(kindOf))
  const kinds = KINDS.filter((k) => k.kind === 'all' || present.has(k.kind))
  const param = b.params.get('kind') as Kind | null
  const kind: Kind = param && kinds.some((k) => k.kind === param) ? param : 'all'
  const shown = kind === 'all' ? list : list.filter((x) => kindOf(x) === kind)
  const pickKind = (k: Kind) => {
    const first = k === 'all' ? undefined : list.find((x) => kindOf(x) === k)
    if (first && (!b.selected || kindOf(b.selected) !== k))
      b.update({ kind: k, provider: first.providerId, catalog: first.catalog.id, type: first.catalog.mediaType, genre: null })
    else b.update({ kind: k === 'all' ? null : k })
  }

  const genreOptions = useMemo(
    () => resolveGenreOptions(b.selected, b.items, b.genre),
    [b.selected, b.items, b.genre],
  )
  const filteredItems = useMemo(
    () => (b.supportsServerGenre ? b.items : filterItemsByGenre(b.items, b.genre)),
    [b.supportsServerGenre, b.items, b.genre],
  )

  const posterCols = COLS_BY_BP[bp].poster

  if (catalogs.loading && !catalogs.data)
    return (
      <div className="space-y-6 pb-8">
        <Header />
        <DiscoverSkeleton cols={posterCols} />
      </div>
    )
  if (catalogs.error) return <ErrorNotice error={catalogs.error} onRetry={catalogs.reload} />
  if (list.length === 0)
    return (
      <div className="space-y-6 pb-8">
        <Header />
        <Empty
          title="No catalogs yet"
          action={
            <Link data-nav className={BTN_PRIMARY_SM} to="/addons">
              Add an extension
            </Link>
          }
        >
          Install an extension that provides catalogs to browse here
        </Empty>
      </div>
    )

  const shape = listShape(filteredItems.length > 0 ? filteredItems : b.items)
  const cols = COLS_BY_BP[bp][shape === 'landscape' ? 'landscape' : 'poster']
  const visibleItems = sliceFlushRows(filteredItems, cols, b.hasMore)
  const clientFilteredEmpty = !b.supportsServerGenre && b.items.length > 0 && filteredItems.length === 0 && !!b.genre
  const timeWindowFilter = b.supportsServerGenre && isTimeWindowOptions(b.selected?.catalog.genres ?? [])

  return (
    <div className="space-y-6 pb-8">
      <header className="flex flex-col justify-between gap-4 lg:flex-row lg:items-end">
        <Header />
        <div className="flex flex-wrap items-center gap-2">
          {kinds.length > 2 && (
            <div role="group" aria-label="Type" className={`${SEGMENTS} select-none`}>
              {kinds.map((k) => (
                <button
                  key={k.kind}
                  type="button"
                  data-nav
                  aria-pressed={kind === k.kind}
                  onClick={() => pickKind(k.kind)}
                  className={`${SEGMENT} select-none ${kind === k.kind ? SEGMENT_ON : SEGMENT_IDLE}`}
                >
                  {k.label}
                </button>
              ))}
            </div>
          )}
          <CatalogSelect
            catalogs={shown}
            value={b.selected && shown.includes(b.selected) ? catalogKey(b.selected) : null}
            onChange={b.select}
          />
          <GenreSelect
            genres={genreOptions}
            value={b.genre}
            allowAll={!b.selected?.catalog.genreRequired}
            allLabel={timeWindowFilter ? 'Any time' : 'All genres'}
            label={timeWindowFilter ? 'Time window' : 'Genre'}
            onChange={b.setGenre}
          />
        </div>
      </header>

      {b.error && <ErrorNotice error={b.error} onRetry={b.reload} />}
      {!b.error && clientFilteredEmpty && !b.loading && (
        <Empty
          title={`No ${b.genre} titles found`}
          action={
            <button type="button" data-nav className={BTN_GLASS_SM} onClick={() => b.setGenre(null)}>
              Show all genres
            </button>
          }
        >
          {b.hasMore
            ? 'None of the loaded titles match this genre yet. Load more or switch back to all genres.'
            : 'None of the titles in this catalog match this genre. Try another genre or catalog.'}
        </Empty>
      )}
      {!b.error && b.items.length === 0 && !b.loading && (
        <Empty title="Nothing in this catalog">Try another genre or catalog, or enable more extensions</Empty>
      )}
      {b.loading && b.items.length === 0 ? (
        <DiscoverSkeleton cols={posterCols} />
      ) : (
        visibleItems.length > 0 && (
          <div className={DISCOVER_GRID[shape]}>
            {visibleItems.map((m) => (
              <PosterCard key={`${m.mediaType}/${m.id}`} item={m} shape={shape} fill withRating />
            ))}
          </div>
        )
      )}
      <LoadMore loading={b.loading} hasMore={b.hasMore} count={b.items.length} onMore={b.loadMore} />
    </div>
  )
}
