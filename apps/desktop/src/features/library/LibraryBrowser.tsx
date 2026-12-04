import { useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { Check, Plus, Search, X } from 'lucide-react'
import { api, isAppError } from '../../services/api'
import { titleHref, typeLabel } from '../../services/format'
import type { LibraryView, MediaSummary } from '../../services/types'
import { useAsync, useToast } from '../../app/state'
import { createCollection, titleKey, useUserLists } from '../../services/userLists'
import { Art } from '../../components/ui'
import { MOODS } from '../browse/MoodRail'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-canvas'
type Kind = 'all' | 'movie' | 'series'
type Sort = 'recent' | 'title' | 'rating'
interface Entry { item: MediaSummary; saved: boolean; started: boolean; fav: boolean; order: number }

const pill = (on: boolean) =>
  `inline-flex h-9 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border px-4 text-[13px] font-medium backdrop-blur-xl transition-colors ${FOCUS} ${
    on ? 'border-accent bg-accent/20 text-ink shadow-[0_0_18px_-6px_var(--accent)]' : 'border-white/[0.12] bg-white/[0.05] text-ink-2 hover:bg-white/[0.1] hover:text-ink'
  }`

function Tile({ e }: { e: Entry }) {
  const m = e.item
  return (
    <Link to={titleHref(m.mediaType, m.id, m.providerId)} className={`group block rounded-xl ${FOCUS}`}>
      <div className="relative aspect-[2/3] overflow-hidden rounded-xl border border-white/[0.1] bg-white/[0.04] transition-transform duration-200 group-hover:scale-[1.03] group-focus-visible:scale-[1.03]">
        <Art src={m.poster} alt="" fallback={m.name} />
        {e.fav && <span className="absolute right-2 top-2 rounded-full bg-black/55 px-2 py-0.5 text-[11px] font-semibold text-white backdrop-blur-md" aria-label="Favorite">★</span>}
        {e.started && !e.saved && <span className="absolute left-2 top-2 rounded-full bg-black/55 px-2 py-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-white/85 backdrop-blur-md">Seen</span>}
      </div>
      <p className="mt-2 truncate text-[13px] font-medium text-ink">{m.name}</p>
      <p className="num truncate text-[11.5px] text-faint">{[typeLabel(m.mediaType), m.releaseInfo, m.rating ? `★ ${m.rating.toFixed(1)}` : null].filter(Boolean).join(' · ')}</p>
    </Link>
  )
}

function AddButton({ item }: { item: MediaSummary }) {
  const toast = useToast()
  const [state, setState] = useState<'idle' | 'busy' | 'done'>('idle')
  return (
    <button
      type="button"
      disabled={state !== 'idle'}
      aria-label={state === 'done' ? `${item.name} added` : `Add ${item.name} to your library`}
      onClick={() => {
        setState('busy')
        api.setFavorite(item.mediaType, item.id, true).then(
          () => setState('done'),
          (e) => { setState('idle'); toast('error', isAppError(e) ? e.message : 'Could not add that') },
        )
      }}
      className={`flex h-9 w-9 items-center justify-center rounded-full border border-white/[0.18] bg-black/55 text-white backdrop-blur-md transition-colors hover:bg-white/25 ${FOCUS}`}
    >
      {state === 'done' ? <Check className="h-4 w-4" aria-hidden="true" /> : <Plus className="h-4 w-4" aria-hidden="true" />}
    </button>
  )
}

/** An empty watchlist is a place to start: smart shelves of things from your add-ons, each one tap from saved. */
function Suggestions({ saved, title, note }: { saved: Set<string>; title: string; note: string }) {
  const home = useAsync(() => api.home().catch(() => null), [])
  const [mood, setMood] = useState(MOODS[1]?.id ?? MOODS[0]?.id ?? '')
  const pool = useMemo(() => {
    const seen = new Set<string>()
    return (home.data?.rows ?? []).flatMap((r) => r.items).filter((m) => !saved.has(titleKey(m)) && (seen.has(titleKey(m)) ? false : (seen.add(titleKey(m)), true)))
  }, [home.data, saved])
  const shelves = useMemo(() => MOODS.map((m) => ({ id: m.id, label: m.label, items: m.pick([...pool]).slice(0, 8) })).filter((s) => s.items.length > 0), [pool])
  const active = shelves.find((s) => s.id === mood) ?? shelves[0]
  return (
    <div className="rounded-3xl border border-white/[0.09] bg-[radial-gradient(ellipse_80%_90%_at_20%_0%,color-mix(in_srgb,var(--accent)_16%,transparent),transparent_70%),rgba(255,255,255,0.025)] p-6 sm:p-8">
      <p className="font-editorial text-[30px] leading-tight text-ink">{title}</p>
      <p className="mt-1.5 max-w-[56ch] text-[13.5px] text-muted">{note}</p>
      {active ? (
        <>
          <div className="chips-scroll mt-5 flex gap-2 overflow-x-auto" role="tablist" aria-label="Smart shelves">
            {shelves.map((s) => <button key={s.id} role="tab" aria-selected={s.id === active.id} type="button" onClick={() => setMood(s.id)} className={pill(s.id === active.id)}>{s.label}</button>)}
          </div>
          <ul className="chips-scroll mt-5 flex list-none snap-x gap-4 overflow-x-auto p-0 pb-2">
            {active.items.map((m) => (
              <li key={titleKey(m)} className="w-[132px] shrink-0 snap-start sm:w-[148px]">
                <div className="relative aspect-[2/3] overflow-hidden rounded-xl border border-white/[0.1] bg-white/[0.04]">
                  <Link to={titleHref(m.mediaType, m.id, m.providerId)} aria-label={m.name} className="block h-full w-full"><Art src={m.poster} alt="" fallback={m.name} /></Link>
                  <div className="absolute bottom-2 right-2"><AddButton item={m} /></div>
                </div>
                <p className="mt-2 truncate text-[12.5px] font-medium text-ink">{m.name}</p>
              </li>
            ))}
          </ul>
        </>
      ) : (
        <div className="mt-5 flex flex-wrap gap-2.5">
          <Link to="/movies" className={pill(false)}>Browse movies</Link>
          <Link to="/series" className={pill(false)}>Browse TV shows</Link>
        </div>
      )}
    </div>
  )
}

/** The Library: everything you've saved, rated or watched in one live-filtered grid, plus your collections. */
export function LibraryBrowser({ data }: { data: LibraryView }) {
  const lists = useUserLists()
  const toast = useToast()
  const [q, setQ] = useState('')
  const [kind, setKind] = useState<Kind>('all')
  const [watchlist, setWatchlist] = useState(false)
  const [favorites, setFavorites] = useState(false)
  const [sort, setSort] = useState<Sort>('recent')
  const [newName, setNewName] = useState('')

  const entries = useMemo(() => {
    const started = new Set(data.history.map((e) => titleKey(e.summary)))
    const favKeys = new Set(Object.entries(lists.ratings).filter(([, r]) => r.stars >= 4).map(([k]) => k))
    const savedKeys = new Set(data.favorites.map(titleKey))
    const seen = new Map<string, Entry>()
    const add = (item: MediaSummary) => {
      const k = titleKey(item)
      if (!seen.has(k)) seen.set(k, { item, saved: savedKeys.has(k), started: started.has(k), fav: favKeys.has(k), order: seen.size })
    }
    data.favorites.forEach(add)
    Object.values(lists.ratings).filter((r) => r.stars >= 4).forEach((r) => add(r.summary))
    data.continueWatching.forEach((e) => add(e.summary))
    data.history.forEach((e) => add(e.summary))
    return [...seen.values()]
  }, [data, lists.ratings])
  const savedKeys = useMemo(() => new Set(entries.filter((e) => e.saved).map((e) => titleKey(e.item))), [entries])

  const shown = useMemo(() => {
    const text = q.trim().toLowerCase()
    const out = entries.filter((e) => {
      if (kind !== 'all' && e.item.mediaType !== kind) return false
      if ((watchlist || favorites) && !((watchlist && e.saved && !e.started) || (favorites && e.fav))) return false
      return !text || e.item.name.toLowerCase().includes(text)
    })
    return out.sort((a, b) => (sort === 'title' ? a.item.name.localeCompare(b.item.name) : sort === 'rating' ? (b.item.rating ?? 0) - (a.item.rating ?? 0) : a.order - b.order))
  }, [entries, q, kind, watchlist, favorites, sort])

  const all = kind === 'all' && !watchlist && !favorites
  const reset = () => { setKind('all'); setWatchlist(false); setFavorites(false) }
  const nothingYet = entries.length === 0
  const typing = q.trim().length > 0

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Library</h1>
          <p>{entries.length} title{entries.length === 1 ? '' : 's'} · saved, rated and watched</p>
        </div>
      </div>

      <div className="mb-7 space-y-3.5">
        <div className="relative max-w-[520px]">
          <Search className="pointer-events-none absolute left-4 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" aria-hidden="true" />
          <input
            id="lib-search"
            type="search"
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Filter your library"
            aria-label="Filter your library"
            autoComplete="off"
            className="h-11 w-full rounded-full border border-white/[0.12] bg-white/[0.05] pl-11 pr-10 text-[14px] text-ink backdrop-blur-xl placeholder:text-muted focus:border-accent/70 focus:outline-none focus:ring-2 focus:ring-accent/40 [&::-webkit-search-cancel-button]:hidden"
          />
          {q && <button type="button" aria-label="Clear filter" onClick={() => setQ('')} className={`absolute right-3 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded-full text-muted hover:bg-white/10 hover:text-ink ${FOCUS}`}><X className="h-3.5 w-3.5" /></button>}
        </div>
        <div className="flex flex-wrap items-center gap-2.5">
          <div className="chips-scroll flex min-w-0 flex-1 gap-2 overflow-x-auto" role="group" aria-label="Filters">
            <button type="button" aria-pressed={all} onClick={reset} className={pill(all)}>All</button>
            <button type="button" aria-pressed={kind === 'movie'} onClick={() => setKind(kind === 'movie' ? 'all' : 'movie')} className={pill(kind === 'movie')}>Movies</button>
            <button type="button" aria-pressed={kind === 'series'} onClick={() => setKind(kind === 'series' ? 'all' : 'series')} className={pill(kind === 'series')}>Series</button>
            <button type="button" aria-pressed={watchlist} onClick={() => setWatchlist((v) => !v)} className={pill(watchlist)}>Watchlist</button>
            <button type="button" aria-pressed={favorites} onClick={() => setFavorites((v) => !v)} className={pill(favorites)}>Favorites</button>
          </div>
          <label className="flex shrink-0 items-center gap-2 text-[12px] text-muted">
            Sort
            <select value={sort} onChange={(e) => setSort(e.target.value as Sort)} aria-label="Sort by" className={`h-9 cursor-pointer rounded-full border border-white/[0.12] bg-[#12141D] px-3.5 text-[13px] font-medium text-ink ${FOCUS}`}>
              <option value="recent">Recently Added</option>
              <option value="title">Title A–Z</option>
              <option value="rating">Rating</option>
            </select>
          </label>
        </div>
      </div>

      {shown.length > 0 ? (
        <div className="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 lg:grid-cols-4 lg:gap-x-5 xl:grid-cols-5 2xl:grid-cols-6" aria-live="polite">
          {shown.map((e) => <Tile key={titleKey(e.item)} e={e} />)}
        </div>
      ) : nothingYet ? (
        <Suggestions saved={savedKeys} title="Your library is a blank screen" note="Save titles with + and they gather here. Start with something from your add-ons." />
      ) : typing ? (
        <p className="py-14 text-center text-[14px] text-muted">Nothing in your library matches “{q.trim()}”. <button type="button" onClick={() => { setQ(''); reset() }} className="text-accent hover:underline">Clear filters</button></p>
      ) : watchlist && !favorites ? (
        <Suggestions saved={savedKeys} title="Nothing on your watchlist" note="Titles you save but haven't started wait here. Pick a smart shelf and add a few." />
      ) : (
        <p className="py-14 text-center text-[14px] text-muted">Nothing here with these filters. <button type="button" onClick={reset} className="text-accent hover:underline">Show everything</button></p>
      )}

      <section className="mt-14" aria-labelledby="collections-h">
        <div className="mb-4 flex items-baseline justify-between gap-4">
          <h2 id="collections-h" className="font-editorial text-[26px] font-normal tracking-[-0.01em] text-ink">Collections</h2>
          <span className="text-[12px] text-muted">Group titles your way</span>
        </div>
        <div className="flex flex-wrap items-center gap-2.5">
          {lists.collections.map((c) => (
            <Link key={c.id} to={`/library?shelf=c:${c.id}`} className={pill(false)}>{c.name}<span className="num text-[11.5px] text-faint">{c.items.length}</span></Link>
          ))}
          <form
            className="flex items-center gap-2"
            onSubmit={(e) => {
              e.preventDefault()
              if (!newName.trim()) return
              createCollection(newName)
              toast('ok', `Created “${newName.trim()}”`)
              setNewName('')
            }}
          >
            <input value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="New collection, like Sunday movies" aria-label="Collection name" maxLength={60} className="h-9 w-[250px] rounded-full border border-dashed border-white/[0.2] bg-transparent px-4 text-[13px] text-ink placeholder:text-muted focus:border-accent/70 focus:outline-none" />
            <button type="submit" disabled={!newName.trim()} className={`${pill(false)} disabled:opacity-40`}><Plus className="h-3.5 w-3.5" aria-hidden="true" />Create</button>
          </form>
        </div>
      </section>
    </>
  )
}
