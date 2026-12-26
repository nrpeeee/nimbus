import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import type { DiscoverCatalog, MediaSummary } from '../../services/types'
import {
  GenreSelect,
  STANDARD_GENRES,
  filterItemsByGenre,
  isTimeWindowOptions,
  resolveGenreOptions,
} from './CatalogControls'
import { DISCOVER_GRID, sliceFlushRows } from './DiscoverPage'
import { supportsServerGenre } from './useCatalog'

function makeCatalog(overrides: Partial<DiscoverCatalog['catalog']> = {}): DiscoverCatalog {
  return {
    providerId: 'streaming-catalogs',
    providerName: 'Streaming Catalogs',
    catalog: {
      id: 'netflix-movies',
      mediaType: 'movie',
      name: 'Netflix',
      supportsSearch: false,
      searchOnly: false,
      supportsSkip: true,
      genres: [],
      genreRequired: false,
      ...overrides,
    },
  }
}

function makeItem(id: string, genres: string[] = []): MediaSummary {
  return {
    id,
    mediaType: 'movie',
    name: `Title ${id}`,
    posterShape: 'poster',
    genres,
    providerId: 'streaming-catalogs',
  }
}

describe('Discover genre filtering', () => {
  it('detects whether a catalog supports server-side genres from its manifest', () => {
    expect(supportsServerGenre(makeCatalog({ genres: [] }))).toBe(false)
    expect(supportsServerGenre(makeCatalog({ genres: ['Action', 'Drama'] }))).toBe(true)
    expect(supportsServerGenre(undefined)).toBe(false)
  })

  it('uses manifest genre order when the catalog supports server-side genres', () => {
    const serverCatalog = makeCatalog({ genres: ['Thriller', 'Action', 'Action', 'Comedy'] })
    const items = [makeItem('1', ['Documentary'])]
    expect(resolveGenreOptions(serverCatalog, items, null)).toEqual(['Thriller', 'Action', 'Comedy'])
  })

  it('derives sorted, case-insensitively deduplicated genres from loaded items for client-only catalogs', () => {
    const netflix = makeCatalog({ genres: [] })
    const items = [
      makeItem('1', ['Drama', 'Sci-Fi']),
      makeItem('2', ['action', 'drama']),
      makeItem('3', ['Comedy', '  ']),
    ]
    expect(resolveGenreOptions(netflix, items, null)).toEqual(['action', 'Comedy', 'Drama', 'Sci-Fi'])
  })

  it('falls back to standard genres while loading or when loaded items have no genre metadata', () => {
    const netflix = makeCatalog({ genres: [] })
    expect(resolveGenreOptions(netflix, [], null)).toEqual([...STANDARD_GENRES])
    expect(resolveGenreOptions(netflix, [makeItem('1', [])], null)).toEqual([...STANDARD_GENRES])
  })

  it('keeps an active genre selectable even if current loaded items do not include it', () => {
    const netflix = makeCatalog({ genres: [] })
    const items = [makeItem('1', ['Drama', 'Comedy'])]
    expect(resolveGenreOptions(netflix, items, 'Western')).toEqual(['Western', 'Comedy', 'Drama'])
  })

  it('filters items client-side case-insensitively and passes through when genre is null', () => {
    const items = [
      makeItem('1', ['Action', 'Thriller']),
      makeItem('2', ['drama']),
      makeItem('3', ['Comedy']),
      makeItem('4', []),
    ]
    expect(filterItemsByGenre(items, null)).toBe(items)
    expect(filterItemsByGenre(items, 'Drama').map((x) => x.id)).toEqual(['2'])
    expect(filterItemsByGenre(items, '  action ').map((x) => x.id)).toEqual(['1'])
    expect(filterItemsByGenre(items, 'Horror')).toEqual([])
  })

  it('renders GenreSelect as a dark CustomSelect with All genres when optional and omits it when required', () => {
    const optionalHtml = renderToStaticMarkup(
      <GenreSelect genres={['Action', 'Drama']} value="Drama" allowAll={true} onChange={vi.fn()} defaultOpen />,
    )
    expect(optionalHtml).not.toContain('<select')
    expect(optionalHtml).toContain('id="genre-select"')
    expect(optionalHtml).toContain('role="combobox"')
    expect(optionalHtml).toContain('role="listbox"')
    expect(optionalHtml).toContain('>All genres<')
    expect(optionalHtml).toContain('aria-selected="true"')
    expect(optionalHtml).toContain('>Drama<')

    const requiredHtml = renderToStaticMarkup(
      <GenreSelect genres={['Action', 'Drama']} value="Action" allowAll={false} onChange={vi.fn()} defaultOpen />,
    )
    expect(requiredHtml).not.toContain('All genres')
    expect(requiredHtml).toContain('aria-selected="true"')
    expect(requiredHtml).toContain('>Action<')
  })

  it('detects time-window options and labels the default option Any time instead of All genres', () => {
    expect(isTimeWindowOptions(['Day', 'Week'])).toBe(true)
    expect(isTimeWindowOptions(['Today', 'This Week', 'Month', 'Year'])).toBe(true)
    expect(isTimeWindowOptions(['Action', 'Drama'])).toBe(false)
    expect(isTimeWindowOptions(['Action', 'Day'])).toBe(false)
    expect(isTimeWindowOptions([])).toBe(false)

    const trendingHtml = renderToStaticMarkup(
      <GenreSelect genres={['Day', 'Week']} value={null} allowAll={true} onChange={vi.fn()} defaultOpen />,
    )
    expect(trendingHtml).toContain('aria-label="Time window"')
    expect(trendingHtml).toContain('>Any time<')
    expect(trendingHtml).toContain('>Day<')
    expect(trendingHtml).toContain('>Week<')
    expect(trendingHtml).not.toContain('All genres')
  })
})

describe('Discover flush grid rows', () => {
  it('uses a responsive 5-column desktop grid scaling down to 4/3/2', () => {
    expect(DISCOVER_GRID.poster).toContain('grid-cols-2')
    expect(DISCOVER_GRID.poster).toContain('sm:grid-cols-3')
    expect(DISCOVER_GRID.poster).toContain('md:grid-cols-4')
    expect(DISCOVER_GRID.poster).toContain('lg:grid-cols-5')
  })

  it('trims orphan bottom-row cards to a multiple of cols while hasMore is true', () => {
    const items = Array.from({ length: 23 }, (_, i) => i)
    expect(sliceFlushRows(items, 5, true)).toHaveLength(20)
    expect(sliceFlushRows(items, 4, true)).toHaveLength(20)
    expect(sliceFlushRows(items, 3, true)).toHaveLength(21)
    expect(sliceFlushRows(items, 2, true)).toHaveLength(22)
  })

  it('keeps the partial final row when the catalog reached its last item (hasMore is false)', () => {
    const items = Array.from({ length: 23 }, (_, i) => i)
    expect(sliceFlushRows(items, 5, false)).toHaveLength(23)
  })

  it('keeps a partial first row when fewer than one full row matches a filter even while hasMore is true', () => {
    const items = [1, 2, 3]
    expect(sliceFlushRows(items, 5, true)).toEqual([1, 2, 3])
    expect(sliceFlushRows([], 5, true)).toEqual([])
  })

  it('returns the original array untouched when already flush or single-column', () => {
    const items = Array.from({ length: 20 }, (_, i) => i)
    expect(sliceFlushRows(items, 5, true)).toBe(items)
    expect(sliceFlushRows([1, 2, 3], 1, true)).toEqual([1, 2, 3])
  })
})
