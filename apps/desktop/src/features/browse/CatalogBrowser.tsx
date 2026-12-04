import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { Bookmark, BookmarkCheck, Info, Play, Star } from 'lucide-react'
import { api, isAppError } from '../../services/api'
import type { AppError, MediaSummary, MediaType } from '../../services/types'
import { useAsync, useToast } from '../../app/state'
import { useSelection } from '../../app/selection'
import { titleHref, typeLabel } from '../../services/format'
import { tintOf } from '../../services/artwork'
import { hoverAmbient } from '../../services/ambient'
import { Art, Empty, ErrorNotice, Spinner } from '../../components/ui'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-canvas'
const key = (p: string, c: string, t: string) => `${p}|${c}|${t}`

function Chips({ label, value, onChange, options }: { label: string; value: string; onChange: (v: string) => void; options: { value: string; label: string }[] }) {
  return (
    <div role="tablist" aria-label={label} className="chips-scroll flex gap-2 overflow-x-auto">
      {options.map((o) => {
        const on = o.value === value
        return (
          <button key={o.value} type="button" role="tab" aria-selected={on} onClick={() => onChange(o.value)} className={`shrink-0 whitespace-nowrap rounded-full border px-3.5 py-1.5 text-[13px] font-medium backdrop-blur-xl transition-colors ${FOCUS} ${on ? 'border-accent bg-accent/20 text-ink' : 'border-hairline bg-ink/[0.04] text-ink-2 hover:bg-ink/[0.08] hover:text-ink'}`}>
            {o.label}
          </button>
        )
      })}
    </div>
  )
}

function LibraryButton({ item }: { item: MediaSummary }) {
  const toast = useToast()
  const [state, setState] = useState<'idle' | 'busy' | 'done'>('idle')
  return (
    <button
      type="button"
      disabled={state !== 'idle'}
      aria-label={state === 'done' ? `${item.name} is in your library` : `Add ${item.name} to library`}
      onClick={(e) => {
        e.stopPropagation()
        setState('busy')
        api.setFavorite(item.mediaType, item.id, true).then(
          () => { setState('done'); toast('ok', `${item.name} added to your library`) },
          (err) => { setState('idle'); toast('error', isAppError(err) ? err.message : 'Could not add that') },
        )
      }}
      className={`flex h-8 items-center gap-1 rounded-full border border-white/[0.16] bg-[#090A0F]/75 px-2.5 text-[11.5px] font-medium text-white backdrop-blur-md transition-colors hover:border-accent/70 hover:bg-[#090A0F]/90 ${FOCUS}`}
    >
      {state === 'done' ? <BookmarkCheck className="h-3.5 w-3.5 text-accent" aria-hidden="true" /> : <Bookmark className="h-3.5 w-3.5" aria-hidden="true" />}
      {state === 'done' ? 'Saved' : '+ Library'}
    </button>
  )
}

function PosterCard({ item }: { item: MediaSummary }) {
  const { selected, inspect } = useSelection()
  const nav = useNavigate()
  const hovering = useRef(false)
  useEffect(() => () => { if (hovering.current) hoverAmbient(null) }, [])
  const isSelected = selected?.id === item.id && selected.mediaType === item.mediaType
  const open = () => nav(titleHref(item.mediaType, item.id, item.providerId))
  return (
    <div
      className="group flex flex-col"
      onMouseEnter={() => {
        hovering.current = true
        void tintOf(item.poster).then((t) => hovering.current && hoverAmbient(t))
      }}
      onMouseLeave={() => {
        hovering.current = false
        hoverAmbient(null)
      }}
    >
      <div
        className={`relative aspect-[2/3] overflow-hidden rounded-xl bg-ink/[0.04] transition-transform duration-200 ease-out group-focus-within:scale-[1.03] group-hover:scale-[1.03] ${
          isSelected ? 'border border-accent/85 ring-1 ring-accent/50' : 'border border-hairline-strong group-hover:border-accent/70 group-focus-within:border-accent/70'
        } group-hover:shadow-[0_0_0_1px_color-mix(in_srgb,var(--accent)_45%,transparent),0_8px_32px_-6px_color-mix(in_srgb,var(--accent)_55%,transparent)] group-focus-within:shadow-[0_0_0_1px_color-mix(in_srgb,var(--accent)_45%,transparent),0_8px_32px_-6px_color-mix(in_srgb,var(--accent)_55%,transparent)]`}
      >
        <button type="button" aria-label={item.name} aria-pressed={isSelected} onClick={() => inspect(item)} onDoubleClick={open} className={`block h-full w-full text-left ${FOCUS}`}>
          <Art src={item.poster} alt="" fallback={item.name} />
        </button>
        <div aria-hidden="true" className="pointer-events-none absolute inset-0 rounded-xl ring-1 ring-inset ring-white/10 transition-all duration-200 group-focus-within:bg-gradient-to-b group-focus-within:from-white/[0.12] group-focus-within:via-transparent group-focus-within:to-black/45 group-hover:bg-gradient-to-b group-hover:from-white/[0.12] group-hover:via-transparent group-hover:to-black/45 group-hover:ring-white/25" />
        <div className="pointer-events-none absolute inset-x-2.5 top-2.5 z-10 flex items-start justify-between gap-2 opacity-0 transition-opacity duration-200 group-focus-within:pointer-events-auto group-focus-within:opacity-100 group-hover:pointer-events-auto group-hover:opacity-100">
          <LibraryButton item={item} />
          {item.rating ? (
            <span className="num flex h-7 items-center gap-1 rounded-full border border-white/[0.16] bg-[#090A0F]/75 px-2 text-[11.5px] font-semibold text-white backdrop-blur-md" aria-label={`Rating ${item.rating.toFixed(1)}`}>
              <Star className="h-3 w-3 fill-[#F5C451] text-[#F5C451]" aria-hidden="true" />{item.rating.toFixed(1)}
            </span>
          ) : null}
        </div>
        <div className="pointer-events-none absolute inset-x-2.5 bottom-2.5 z-10 flex items-center justify-between gap-2 opacity-0 transition-opacity duration-200 group-focus-within:pointer-events-auto group-focus-within:opacity-100 group-hover:pointer-events-auto group-hover:opacity-100">
          <button type="button" aria-label={`Play ${item.name}`} onClick={(e) => { e.stopPropagation(); open() }} className={`flex h-9 w-9 items-center justify-center rounded-full bg-[#F4F6FB] text-[#090A0F] ring-1 ring-white/20 transition-transform duration-150 hover:scale-105 hover:bg-white ${FOCUS}`}>
            <Play className="ml-0.5 h-4 w-4 fill-current" aria-hidden="true" />
          </button>
          <button type="button" aria-label={`Details for ${item.name}`} onClick={(e) => { e.stopPropagation(); inspect(item) }} className={`flex h-8 w-8 items-center justify-center rounded-full border border-white/[0.14] bg-[#09090B]/70 text-white/90 backdrop-blur-md transition-colors hover:bg-white/20 hover:text-white ${FOCUS}`}>
            <Info className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
      <div className="mt-2.5 space-y-0.5 px-0.5">
        <h3 className="truncate text-[13px] font-medium leading-snug text-ink">{item.name}</h3>
        {item.releaseInfo && <p className="truncate num text-[11.5px] leading-snug text-faint">{item.releaseInfo}</p>}
      </div>
    </div>
  )
}

/**
 * The "Movies" section: a heading with two pickers (which catalog, which genre) and a poster grid that loads more on
 * request. `kind` limits it to one kind of catalog; 'auto' uses movies if any add-on has them, else whatever exists.
 */
const QUICK = [
  { id: 'trending', label: 'Trending', test: () => true },
  { id: 'top', label: 'Top Rated', test: (m: MediaSummary) => (m.rating ?? 0) >= 7.5 },
  { id: 'hdr', label: '4K HDR', test: (m: MediaSummary) => /\b(4k|uhd|hdr|2160p?)\b/i.test(`${m.name} ${m.description ?? ''}`) },
  { id: 'thriller', label: 'Thriller', test: (m: MediaSummary) => m.genres.some((g) => /thriller/i.test(g)) },
  { id: 'scifi', label: 'Sci-Fi', test: (m: MediaSummary) => m.genres.some((g) => /sci-?fi/i.test(g)) },
  { id: 'doc', label: 'Documentary', test: (m: MediaSummary) => m.genres.some((g) => /documentary/i.test(g)) },
]

/** A compact editorial banner for one curated collection, built from what's already loaded. */
function EditorialBanner({ items, kind, onExplore }: { items: MediaSummary[]; kind: MediaType | undefined; onExplore: (id: string) => void }) {
  const { inspect } = useSelection()
  const sci = items.filter((m) => m.genres.some((g) => /sci-?fi/i.test(g)))
  const useSci = kind !== 'movie' && sci.length >= 3
  const pool = useSci ? sci : items
  const picks = [...pool].sort((a, b) => (b.rating ?? 0) - (a.rating ?? 0)).slice(0, 4)
  if (picks.length < 3) return null
  const [lead] = picks
  const title = useSci ? 'Critically Acclaimed Sci-Fi' : kind === 'movie' ? 'Festival Standouts' : 'Critically Acclaimed Series'
  return (
    <section aria-label={title} className="relative mb-5 flex min-h-[148px] items-center justify-between gap-6 overflow-hidden rounded-3xl border border-white/[0.09] px-6 py-5 sm:px-8">
      <div aria-hidden="true" className="absolute inset-0 -z-10 scale-125 bg-cover bg-center opacity-40 blur-2xl" style={{ backgroundImage: lead?.poster ? `url("${lead.poster}")` : undefined }} />
      <div aria-hidden="true" className="absolute inset-0 -z-10 bg-[linear-gradient(90deg,#090A0F_8%,rgba(9,10,15,0.7)_55%,rgba(9,10,15,0.35))]" />
      <div className="min-w-0">
        <p className="num text-[11px] uppercase tracking-[0.14em] text-accent">Curated collection · {picks.length} picks</p>
        <h2 className="mt-1 font-editorial text-[34px] leading-[1.05] text-ink sm:text-[40px]">{title}</h2>
        <p className="mt-1 max-w-[46ch] truncate text-[13px] text-muted">{picks.map((m) => m.name).join(' · ')}</p>
        <button type="button" onClick={() => onExplore(useSci ? 'scifi' : 'top')} className={`mt-3 h-8 rounded-full border border-white/[0.18] bg-white/[0.08] px-4 text-[12.5px] font-medium text-ink backdrop-blur-md transition-colors hover:bg-white/[0.16] ${FOCUS}`}>
          Explore collection
        </button>
      </div>
      <div className="hidden shrink-0 items-center sm:flex" aria-label="Collection titles">
        {picks.map((m, i) => (
          <button key={`${m.mediaType}/${m.id}`} type="button" aria-label={m.name} onClick={() => inspect(m)} style={{ marginLeft: i ? -26 : 0, transform: `rotate(${(i - 1.5) * 3}deg)`, zIndex: 4 - i }} className={`h-[112px] w-[75px] overflow-hidden rounded-lg border border-white/20 bg-ink/[0.06] shadow-[0_8px_24px_rgba(0,0,0,0.5)] transition-transform hover:-translate-y-1.5 ${FOCUS}`}>
            <Art src={m.poster} alt="" fallback={m.name} />
          </button>
        ))}
      </div>
    </section>
  )
}

export function CatalogBrowser({ kind }: { kind: MediaType | 'auto' }) {
  const catalogs = useAsync(() => api.discoverCatalogs(), [])
  const all = useMemo(() => catalogs.data ?? [], [catalogs.data])
  const resolved: MediaType | undefined = kind === 'auto' ? (all.some((x) => x.catalog.mediaType === 'movie') ? 'movie' : all[0]?.catalog.mediaType) : kind
  const list = useMemo(() => all.filter((x) => !resolved || x.catalog.mediaType === resolved), [all, resolved])

  const [pick, setPick] = useState<string | null>(null)
  const [genre, setGenre] = useState('')
  const [quick, setQuick] = useState('trending')
  const current = list.find((x) => key(x.providerId, x.catalog.id, x.catalog.mediaType) === pick) ?? list.find((x) => !x.catalog.searchOnly) ?? list[0]
  const currentKey = current ? key(current.providerId, current.catalog.id, current.catalog.mediaType) : null
  const genres = current?.catalog.genres ?? []
  // A catalog that can only be browsed by genre starts on its first one.
  const activeGenre = genre && genres.includes(genre) ? genre : current?.catalog.genreRequired ? (genres[0] ?? '') : ''

  const [items, setItems] = useState<MediaSummary[]>([])
  const [skip, setSkip] = useState(0)
  const [more, setMore] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<AppError | null>(null)
  const seq = useRef(0)
  const load = async (reset: boolean) => {
    if (!current) return
    const id = ++seq.current
    setLoading(true)
    setError(null)
    try {
      const from = reset ? 0 : skip
      const page = await api.catalogPage({ providerId: current.providerId, catalogId: current.catalog.id, mediaType: current.catalog.mediaType, genre: activeGenre || null, skip: from })
      if (id !== seq.current) return
      setSkip(from + page.items.length)
      setMore(page.hasMore)
      setItems((prev) => {
        const seen = new Set<string>()
        return [...(reset ? [] : prev), ...page.items].filter((m) => (seen.has(`${m.mediaType}/${m.id}`) ? false : (seen.add(`${m.mediaType}/${m.id}`), true)))
      })
    } catch (e) {
      if (id === seq.current) setError(isAppError(e) ? e : { code: 'invalid', message: String(e) })
    } finally {
      if (id === seq.current) setLoading(false)
    }
  }
  useEffect(() => {
    setItems([])
    setQuick('trending')
    setSkip(0)
    setMore(false)
    if (currentKey) void load(true)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [currentKey, activeGenre])

  const quickDef = QUICK.find((q) => q.id === quick) ?? QUICK[0]!
  const shown = useMemo(() => {
    const f = items.filter(quickDef.test)
    return quick === 'top' ? [...f].sort((a, b) => (b.rating ?? 0) - (a.rating ?? 0)) : f
  }, [items, quick, quickDef])
  const heading = resolved ? `Browse ${typeLabel(resolved, true).toLowerCase()}` : 'Browse all'
  if (catalogs.loading) return <div className="grid place-items-center py-16"><Spinner /></div>
  if (catalogs.error) return <ErrorNotice error={catalogs.error} onRetry={catalogs.reload} />
  if (list.length === 0) {
    return (
      <Empty title={resolved ? `No ${typeLabel(resolved, true).toLowerCase()} catalogs yet` : 'No catalogs yet'} action={<Link className="btn pill primary" to="/addons">Add an add-on</Link>}>
        Install an add-on that provides catalogs to browse here.
      </Empty>
    )
  }
  return (
    <section aria-label={heading} className="relative z-10 pb-10">
      <EditorialBanner items={items} kind={resolved} onExplore={setQuick} />
      <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <h2 className="font-editorial text-[28px] font-normal tracking-[-0.01em] text-ink sm:text-[32px]">{heading}</h2>
      </div>
      <div className="mb-6 space-y-2.5">
        <Chips label="Mood and genre" value={quick} onChange={setQuick} options={QUICK.map((q) => ({ value: q.id, label: q.label }))} />
        {list.length > 1 && <Chips label="Catalog" value={currentKey ?? ''} onChange={(v) => { setPick(v); setGenre('') }} options={list.map((x) => ({ value: key(x.providerId, x.catalog.id, x.catalog.mediaType), label: x.catalog.name }))} />}
        {genres.length > 0 && <Chips label="Category" value={activeGenre} onChange={setGenre} options={[...(current?.catalog.genreRequired ? [] : [{ value: '', label: 'All' }]), ...genres.map((g) => ({ value: g, label: g }))]} />}
      </div>
      {error && <ErrorNotice error={error} onRetry={() => load(true)} />}
      {!error && !loading && items.length > 0 && shown.length === 0 && <p className="py-10 text-center text-sm text-muted">No {quickDef.label} titles in what's loaded yet. {more ? 'Load more to keep looking.' : 'Try another pill.'}</p>}
      {!error && !loading && items.length === 0 && <p className="py-10 text-center text-sm text-muted">Nothing in this catalog. Try another category.</p>}
      <div className="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 lg:gap-x-5 lg:gap-y-7 xl:grid-cols-4">
        {shown.map((m) => <PosterCard key={`${m.mediaType}/${m.id}`} item={m} />)}
      </div>
      <div className="mt-8 flex justify-center">
        {loading ? items.length > 0 && <Spinner /> : more && <button type="button" className={`h-10 rounded-full border border-hairline-strong bg-ink/[0.06] px-6 text-[13px] font-medium text-ink hover:bg-ink/[0.1] ${FOCUS}`} onClick={() => load(false)}>Load more</button>}
      </div>
    </section>
  )
}
