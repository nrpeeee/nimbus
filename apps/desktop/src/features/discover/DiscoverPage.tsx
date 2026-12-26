import { Link } from 'react-router-dom'
import { api } from '../../services/api'
import type { DiscoverCatalog } from '../../services/types'
import { useAppEvents, useAsync } from '../../app/state'
import { Empty, ErrorNotice, GRID, PosterCard, SkeletonGrid, listShape } from '../../components/ui'
import { BTN_PRIMARY_SM, PAGE_SUB, PAGE_TITLE, SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON } from '../../components/glass'
import { CatalogSelect, GenreChips, LoadMore } from './CatalogControls'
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

  if (catalogs.loading && !catalogs.data)
    return (
      <div className="space-y-6 pb-8">
        <Header />
        <SkeletonGrid />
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

  const shape = listShape(b.items)
  return (
    <div className="space-y-6 pb-8">
      <header className="flex flex-col justify-between gap-4 sm:flex-row sm:items-end">
        <Header />
        <div className="flex flex-wrap items-center gap-2">
          {kinds.length > 2 && (
            <div role="group" aria-label="Type" className={SEGMENTS}>
              {kinds.map((k) => (
                <button
                  key={k.kind}
                  type="button"
                  data-nav
                  aria-pressed={kind === k.kind}
                  onClick={() => pickKind(k.kind)}
                  className={`${SEGMENT} ${kind === k.kind ? SEGMENT_ON : SEGMENT_IDLE}`}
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
        </div>
      </header>

      <GenreChips selected={b.selected} genre={b.genre} onChange={b.setGenre} />

      {b.error && <ErrorNotice error={b.error} onRetry={b.reload} />}
      {!b.error && b.items.length === 0 && !b.loading && (
        <Empty title="Nothing in this catalog">Try another genre or catalog, or enable more extensions</Empty>
      )}
      {b.loading && b.items.length === 0 ? (
        <SkeletonGrid />
      ) : (
        b.items.length > 0 && (
          <div className={GRID[shape]}>
            {b.items.map((m) => (
              <PosterCard key={`${m.mediaType}/${m.id}`} item={m} shape={shape} fill withRating />
            ))}
          </div>
        )
      )}
      <LoadMore loading={b.loading} hasMore={b.hasMore} count={b.items.length} onMore={b.loadMore} />
    </div>
  )
}
