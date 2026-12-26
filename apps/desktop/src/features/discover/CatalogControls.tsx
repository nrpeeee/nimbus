import { useMemo } from 'react'
import type { DiscoverCatalog, MediaSummary } from '../../services/types'
import { typeLabel } from '../../services/format'
import { CustomSelect } from '../../components/controls'
import { Spinner } from '../../components/ui'
import { BTN_GLASS_SM, CHIP, CHIP_IDLE, CHIP_ON } from '../../components/glass'
import { catalogKey, supportsServerGenre } from './useCatalog'

/** Fallback genre list while a client-filtered catalog is loading or when items carry no genre metadata. */
export const STANDARD_GENRES = [
  'Action',
  'Adventure',
  'Animation',
  'Comedy',
  'Crime',
  'Documentary',
  'Drama',
  'Family',
  'Fantasy',
  'History',
  'Horror',
  'Music',
  'Mystery',
  'Romance',
  'Science Fiction',
  'Thriller',
  'War',
  'Western',
] as const

export function normalizeGenre(g: string): string {
  return g.trim().toLowerCase()
}

const TIME_WINDOW_LABELS = new Set([
  'day',
  'daily',
  'today',
  'week',
  'weekly',
  'this week',
  'past week',
  'last week',
  'month',
  'monthly',
  'this month',
  'past month',
  'last month',
  'year',
  'yearly',
  'this year',
  'past year',
  'last year',
  'all time',
  'all-time',
  '24h',
  '7d',
  '30d',
  '24 hours',
  '7 days',
  '30 days',
])

/**
 * True when a catalog's server-side `genre` extra actually represents time windows (e.g. TMDB Trending's
 * `Day` / `Week`) rather than content genres.
 */
export function isTimeWindowOptions(options: readonly string[]): boolean {
  const cleaned = options.map(normalizeGenre).filter(Boolean)
  return cleaned.length > 0 && cleaned.every((o) => TIME_WINDOW_LABELS.has(o))
}

/**
 * Genre options for the Discover filter bar:
 * - Catalogs advertising server-side `genre` use their manifest's list in manifest order.
 * - Catalogs without server-side `genre` derive unique sorted genres from loaded items, falling back to
 *   `STANDARD_GENRES` while loading or when items have no genre metadata.
 */
export function resolveGenreOptions(
  selected: DiscoverCatalog | undefined,
  items: Pick<MediaSummary, 'genres'>[],
  activeGenre: string | null,
): string[] {
  if (supportsServerGenre(selected)) {
    const seen = new Set<string>()
    const manifestGenres: string[] = []
    for (const g of selected!.catalog.genres) {
      if (!g.trim() || seen.has(g)) continue
      seen.add(g)
      manifestGenres.push(g)
    }
    if (activeGenre && !manifestGenres.includes(activeGenre)) {
      return [activeGenre, ...manifestGenres]
    }
    return manifestGenres
  }

  const seen = new Set<string>()
  const fromItems: string[] = []
  for (const item of items) {
    for (const raw of item.genres) {
      const trimmed = raw.trim()
      if (!trimmed) continue
      const key = trimmed.toLowerCase()
      if (seen.has(key)) continue
      seen.add(key)
      fromItems.push(trimmed)
    }
  }
  fromItems.sort((a, b) => a.localeCompare(b))
  const base = fromItems.length > 0 ? fromItems : [...STANDARD_GENRES]
  if (activeGenre && !base.some((g) => normalizeGenre(g) === normalizeGenre(activeGenre))) {
    return [activeGenre, ...base]
  }
  return base
}

/** Client-side case-insensitive genre filter for catalogs without server-side genre support. */
export function filterItemsByGenre<T extends Pick<MediaSummary, 'genres'>>(items: T[], genre: string | null): T[] {
  if (!genre) return items
  const want = normalizeGenre(genre)
  if (!want) return items
  return items.filter((item) => item.genres.some((g) => normalizeGenre(g) === want))
}

/** Which add-on catalog to browse, as a dark custom dropdown. */
export function CatalogSelect({
  catalogs,
  value,
  onChange,
}: {
  catalogs: DiscoverCatalog[]
  value: string | null
  onChange: (x: DiscoverCatalog) => void
}) {
  const options = useMemo(
    () =>
      catalogs.map((x) => ({
        value: catalogKey(x),
        label: `${x.catalog.name} · ${typeLabel(x.catalog.mediaType, true)} — ${x.providerName}`,
      })),
    [catalogs],
  )
  return (
    <div className="inline-flex max-w-[min(360px,70vw)] items-center">
      <label className="sr-only" htmlFor="catalog-select">Catalog</label>
      <CustomSelect
        id="catalog-select"
        aria-label="Catalog"
        options={options}
        value={value ?? ''}
        onChange={(next) => {
          const x = catalogs.find((c) => catalogKey(c) === next)
          if (x) onChange(x)
        }}
      />
    </div>
  )
}

/** Genre (or time-window) filter dropdown, kept visible alongside CatalogSelect on Discover. */
export function GenreSelect({
  genres,
  value,
  allowAll = true,
  allLabel,
  label,
  onChange,
  defaultOpen,
}: {
  genres: string[]
  value: string | null
  allowAll?: boolean
  allLabel?: string
  label?: string
  onChange: (g: string | null) => void
  defaultOpen?: boolean
}) {
  const timeWindow = isTimeWindowOptions(genres)
  const resolvedAllLabel = allLabel ?? (timeWindow ? 'Any time' : 'All genres')
  const resolvedLabel = label ?? (timeWindow ? 'Time window' : 'Genre')
  const options = useMemo(
    () => [
      ...(allowAll ? [{ value: '', label: resolvedAllLabel }] : []),
      ...genres.map((g) => ({ value: g, label: g })),
    ],
    [allowAll, resolvedAllLabel, genres],
  )
  return (
    <div className="inline-flex max-w-[min(220px,50vw)] select-none items-center">
      <label className="sr-only" htmlFor="genre-select">{resolvedLabel}</label>
      <CustomSelect
        id="genre-select"
        aria-label={resolvedLabel}
        options={options}
        value={value ?? ''}
        onChange={(next) => onChange(next || null)}
        defaultOpen={defaultOpen}
      />
    </div>
  )
}

/** The catalog's genres as the design's chips. "All" only when the catalog can be browsed without a genre. */
export function GenreChips({ selected, genre, onChange }: { selected: DiscoverCatalog | undefined; genre: string | null; onChange: (g: string | null) => void }) {
  if (!selected || selected.catalog.genres.length === 0) return null
  return (
    <div role="group" aria-label="Genre" className="flex flex-wrap select-none items-center gap-1.5">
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
