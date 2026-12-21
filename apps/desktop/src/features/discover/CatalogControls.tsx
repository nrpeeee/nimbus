import { ChevronDown } from 'lucide-react'
import type { DiscoverCatalog } from '../../services/types'
import { typeLabel } from '../../services/format'
import { Spinner } from '../../components/ui'
import { BTN_GLASS_SM, CHIP, CHIP_IDLE, CHIP_ON } from '../../components/glass'
import { catalogKey } from './useCatalog'

/** Which add-on catalog to browse, as a select. */
export function CatalogSelect({
  catalogs,
  value,
  onChange,
}: {
  catalogs: DiscoverCatalog[]
  value: string | null
  onChange: (x: DiscoverCatalog) => void
}) {
  return (
    <div className="relative">
      <label className="sr-only" htmlFor="catalog-select">Catalog</label>
      <select
        id="catalog-select"
        value={value ?? ''}
        onChange={(e) => {
          const x = catalogs.find((c) => catalogKey(c) === e.target.value)
          if (x) onChange(x)
        }}
        className="max-w-[min(360px,70vw)] h-8 cursor-pointer appearance-none truncate rounded-lg border border-white/[0.08] bg-well pl-3 pr-9 text-[13px] text-pearl transition-colors hover:border-white/15 nimbus-focus"
      >
        {catalogs.map((x) => (
          <option key={catalogKey(x)} value={catalogKey(x)}>
            {x.catalog.name} · {typeLabel(x.catalog.mediaType, true)} — {x.providerName}
          </option>
        ))}
      </select>
      <ChevronDown className="pointer-events-none absolute right-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted" aria-hidden="true" />
    </div>
  )
}

/** The catalog's genres as the design's chips. "All" only when the catalog can be browsed without a genre. */
export function GenreChips({ selected, genre, onChange }: { selected: DiscoverCatalog | undefined; genre: string | null; onChange: (g: string | null) => void }) {
  if (!selected || selected.catalog.genres.length === 0) return null
  return (
    <div role="group" aria-label="Genre" className="flex flex-wrap items-center gap-1.5">
      {!selected.catalog.genreRequired && (
        <button type="button" data-nav aria-pressed={!genre} className={`${CHIP} ${!genre ? CHIP_ON : CHIP_IDLE}`} onClick={() => onChange(null)}>
          All
        </button>
      )}
      {selected.catalog.genres.map((g) => (
        <button key={g} type="button" data-nav aria-pressed={genre === g} className={`${CHIP} ${genre === g ? CHIP_ON : CHIP_IDLE}`} onClick={() => onChange(g)}>
          {g}
        </button>
      ))}
    </div>
  )
}

/** "Load more" under a catalog grid, or a spinner while the next page comes. */
export function LoadMore({ loading, hasMore, count, onMore }: { loading: boolean; hasMore: boolean; count: number; onMore: () => void }) {
  return (
    <div className="flex min-h-12 justify-center pt-8">
      {loading ? (
        count > 0 && <Spinner />
      ) : (
        hasMore && (
          <button type="button" data-nav className={BTN_GLASS_SM} onClick={onMore}>
            Load more
          </button>
        )
      )}
    </div>
  )
}
