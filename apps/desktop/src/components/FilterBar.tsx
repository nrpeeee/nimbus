import { useEffect, useRef, useState, type ReactNode } from 'react'
import type { MediaSummary } from '../services/types'
import { Popover } from './Popover'
import * as Icon from './Icons'

export interface Filters {
  text: string
  /** A decade id from DECADES, or null for any year. */
  year: string | null
  genres: string[]
  /** Minimum IMDb rating, or null for any. */
  rating: number | null
}
export const NO_FILTERS: Filters = { text: '', year: null, genres: [], rating: null }

export const DECADES: [id: string, label: string, test: (y: number) => boolean][] = [
  ['2020s', '2020s', (y) => y >= 2020],
  ['2010s', '2010s', (y) => y >= 2010 && y < 2020],
  ['2000s', '2000s', (y) => y >= 2000 && y < 2010],
  ['1990s', '1990s', (y) => y >= 1990 && y < 2000],
  ['older', 'Before 1990', (y) => y < 1990],
]
const RATINGS = [6, 7, 8, 9]

/** The first year in an add-on's release text ("2017", "2011–2019"). */
export function releaseYear(info?: string | null): number | null {
  const m = info?.match(/\b(18|19|20)\d{2}\b/)
  return m ? Number(m[0]) : null
}

/** Keep the titles that pass every filter. `withGenres: false` when the catalog already filtered by genre. */
export function applyFilters<T extends Pick<MediaSummary, 'name' | 'releaseInfo' | 'rating' | 'genres'>>(items: T[], f: Filters, withGenres = true): T[] {
  const text = f.text.trim().toLowerCase()
  const decade = DECADES.find(([id]) => id === f.year)
  return items.filter((m) => {
    if (text && !m.name.toLowerCase().includes(text)) return false
    if (decade) {
      const y = releaseYear(m.releaseInfo)
      if (y === null || !decade[2](y)) return false
    }
    if (f.rating !== null && !((m.rating ?? 0) >= f.rating)) return false
    if (withGenres && f.genres.length > 0 && !m.genres.some((g) => f.genres.includes(g))) return false
    return true
  })
}

export const isFiltered = (f: Filters) => f.text.trim() !== '' || f.year !== null || f.genres.length > 0 || f.rating !== null

function Field({ label, htmlFor, children }: { label: string; htmlFor?: string; children: ReactNode }) {
  return (
    <div className="fb-field">
      {htmlFor ? <label className="fb-label" htmlFor={htmlFor}>{label}</label> : <span className="fb-label">{label}</span>}
      {children}
    </div>
  )
}

/**
 * The filter bar under the top bar on Discover, Search and Library: a search field, year, a multi-select genre panel
 * (stays open while you tick several), minimum IMDb rating, and the amber Search button that applies them.
 * `live` applies typing at once (the Search page); otherwise changes wait for the button or Enter.
 */
export function FilterBar({
  value,
  onApply,
  genres,
  live = false,
  autoFocus = false,
  placeholder = 'Search',
  inputId = 'fb-text',
  catalog,
  onSubmit,
  order = 'browse',
}: {
  value: Filters
  onApply: (f: Filters) => void
  genres: string[]
  live?: boolean
  autoFocus?: boolean
  placeholder?: string
  inputId?: string
  /** A catalog picker, shown after the search field. Choosing one applies at once (it loads a different list). */
  catalog?: { options: { value: string; label: string }[]; value: string; onChange: (value: string) => void }
  /** Called when the Search button (or Enter) is used, after the filters are applied: a live bar uses it to refresh now. */
  onSubmit?: () => void
  /** Library puts the rating before the genre; browsing pages put genre first. */
  order?: 'browse' | 'library'
}) {
  const [draft, setDraft] = useState(value)
  // Outside changes (Clear, a link with filters) replace the draft.
  useEffect(() => setDraft(value), [value])
  // Built from the latest draft, so several quick changes (ticking genres) all count.
  const latest = useRef(draft)
  latest.current = draft
  const set = (patch: Partial<Filters> | ((f: Filters) => Partial<Filters>)) => {
    const next = { ...latest.current, ...(typeof patch === 'function' ? patch(latest.current) : patch) }
    latest.current = next
    setDraft(next)
    if (live) onApply(next)
  }
  const toggleGenre = (g: string) => set((f) => ({ genres: f.genres.includes(g) ? f.genres.filter((x) => x !== g) : [...f.genres, g] }))
  const genreLabel = draft.genres.length === 0 ? 'Genre' : draft.genres.length === 1 ? draft.genres[0] : `${draft.genres.length} genres`

  const year = (
      <Field label="Year" htmlFor={`${inputId}-year`}>
        <span className="fb-select">
          <select id={`${inputId}-year`} value={draft.year ?? ''} onChange={(e) => set({ year: e.target.value || null })}>
            <option value="">{order === 'library' ? 'Choose year' : 'Year'}</option>
            {DECADES.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </select>
          <Icon.ChevronDown />
        </span>
      </Field>
  )
  const genre = (
      <Field label="Genre">
        <Popover
          label={`Genres${draft.genres.length ? `: ${draft.genres.join(', ')}` : ''}`}
          triggerClass={`fb-select fb-pop-trigger${draft.genres.length ? ' set' : ''}`}
          align="end"
          className="genre-pop"
          trigger={<><span className="fb-value">{genreLabel}</span><Icon.ChevronDown /></>}
        >
          {(close) => (
            <>
              {genres.length === 0 && <div className="pop-note">This catalog has no genres to pick from.</div>}
              <div className="genre-grid" role="group" aria-label="Genres">
                {genres.map((g) => {
                  const on = draft.genres.includes(g)
                  return (
                    <button type="button" key={g} className={`genre-opt${on ? ' on' : ''}`} aria-pressed={on} onClick={() => toggleGenre(g)}>
                      <span className="genre-check" aria-hidden="true">{on && <Icon.Check />}</span>
                      {g}
                    </button>
                  )
                })}
              </div>
              <div className="genre-foot">
                <button type="button" className="pop-link" onClick={() => set({ genres: [] })} disabled={draft.genres.length === 0}>Clear genres</button>
                <button type="button" className="btn pill sm" onClick={close}>Done</button>
              </div>
            </>
          )}
        </Popover>
      </Field>
  )
  const rating = (
      <Field label="IMDb rating" htmlFor={`${inputId}-rating`}>
        <span className="fb-select">
          <select id={`${inputId}-rating`} value={draft.rating ?? ''} onChange={(e) => set({ rating: e.target.value ? Number(e.target.value) : null })}>
            <option value="">IMDb rating</option>
            {RATINGS.map((r) => <option key={r} value={r}>{r}+</option>)}
          </select>
          <Icon.ChevronDown />
        </span>
      </Field>
  )

  return (
    <form
      className="filter-bar"
      role="search"
      onSubmit={(e) => {
        e.preventDefault()
        onApply(latest.current)
        onSubmit?.()
      }}
    >
      <Field label="Search" htmlFor={inputId}>
        <span className="fb-input">
          <input
            id={inputId}
            type="search"
            value={draft.text}
            onChange={(e) => set({ text: e.target.value })}
            placeholder={placeholder}
            autoFocus={autoFocus}
            autoComplete="off"
            spellCheck={false}
            maxLength={200}
          />
          <Icon.Search />
        </span>
      </Field>
      {catalog && catalog.options.length > 1 && (
        <Field label="Catalog" htmlFor={`${inputId}-catalog`}>
          <span className="fb-select fb-catalog">
            <select id={`${inputId}-catalog`} value={catalog.value} onChange={(e) => catalog.onChange(e.target.value)}>
              {catalog.options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
            </select>
            <Icon.ChevronDown />
          </span>
        </Field>
      )}
      {year}
      {order === 'library' ? <>{rating}{genre}</> : <>{genre}{rating}</>}
      <button type="submit" className="btn cta fb-go"><Icon.Search /> Search</button>
    </form>
  )
}
