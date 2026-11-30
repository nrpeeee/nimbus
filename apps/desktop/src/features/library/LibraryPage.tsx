import { useMemo, useState, type ComponentType, type ReactNode, type SVGProps } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { api } from '../../services/api'
import { fmtDate, fmtTime, titleHref } from '../../services/format'
import type { MediaSummary, WatchEntry } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { createCollection, deleteCollection, titleKey, useUserLists } from '../../services/userLists'
import { Art, Empty, ErrorNotice, Row, SkeletonRow } from '../../components/ui'
import { applyFilters, FilterBar, isFiltered, NO_FILTERS, type Filters } from '../../components/FilterBar'
import { WideCard } from '../../components/Cards'
import * as Icon from '../../components/Icons'

type Kind = 'all' | 'movie' | 'series'
type Status = 'all' | 'watched' | 'progress'

/** Narrow a list by what the user typed and the kind of title. Matching ignores case. */
export function matches(name: string, mediaType: string, text: string, kind: Kind) {
  return (kind === 'all' || mediaType === kind) && (!text.trim() || name.toLowerCase().includes(text.trim().toLowerCase()))
}

interface Shelf {
  id: string
  icon: ComponentType<SVGProps<SVGSVGElement>>
  title: string
  hint: string
  items: MediaSummary[]
  /** Progress per title, for Continue Watching. */
  progress?: Map<string, WatchEntry['progress']>
  empty: string
  collection?: boolean
}

export function LibraryPage() {
  const lib = useAsync(() => api.library(), [])
  const lists = useUserLists()
  const [params, setParams] = useSearchParams()
  const open = params.get('shelf')
  const [filters, setFilters] = useState<Filters>(NO_FILTERS)
  const [status, setStatus] = useState<Status>('watched')
  const [newName, setNewName] = useState('')
  const toast = useToast()
  const run = (f: () => Promise<unknown>, ok: string) =>
    f().then(
      () => toast('ok', ok),
      (e) => toast('error', (e as { message?: string })?.message ?? 'That did not work'),
    )
  useAppEvents((e) => e.kind === 'libraryChanged' && lib.reload())
  // Correcting a saved position: which row is being edited, and what was typed.
  const [fixing, setFixing] = useState<string | null>(null)
  const [fixText, setFixText] = useState('')
  const setOpen = (id: string | null) => setParams(id ? { shelf: id } : {})

  const head = (tools: ReactNode) => (
    <div className="page-head">
      <div>
        <h1>Library</h1>
        <p>Your shelves, stored on this device. Works offline.</p>
      </div>
      {tools}
    </div>
  )

  // Genres to offer: whatever the titles in your library carry.
  const genreChoices = useMemo(() => {
    const d = lib.data
    if (!d) return []
    const all = [...d.favorites, ...d.continueWatching.map((e) => e.summary), ...d.history.map((e) => e.summary), ...Object.values(lists.ratings).map((r) => r.summary)]
    return [...new Set(all.flatMap((m) => m.genres))].sort()
  }, [lib.data, lists.ratings])

  if (lib.loading && !lib.data) return <>{head(null)}<SkeletonRow wide count={4} /><SkeletonRow /></>
  if (lib.error) return <ErrorNotice error={lib.error} onRetry={lib.reload} />
  const d = lib.data!

  const keep = (m: MediaSummary) => applyFilters([m], filters).length > 0
  const started = new Set(d.history.map((e) => titleKey(e.summary)))
  const shelves: Shelf[] = [
    {
      id: 'continue',
      icon: Icon.Clock,
      title: 'Continue watching',
      hint: 'Pick up where you left off',
      items: d.continueWatching.map((e) => e.summary),
      progress: new Map(d.continueWatching.map((e) => [titleKey(e.summary), e.progress])),
      empty: 'Start something and it appears here.',
    },
    {
      id: 'want',
      icon: Icon.Bookmark,
      title: 'Watch later',
      hint: 'Saved, not started yet',
      items: d.favorites.filter((m) => !started.has(titleKey(m))),
      empty: 'Use Add to library (+) on any title to save it for later.',
    },
    {
      id: 'favorites',
      icon: Icon.Heart,
      title: 'Favorites',
      hint: 'Titles you rated 4 stars or more',
      items: Object.values(lists.ratings).filter((r) => r.stars >= 4).sort((a, b) => b.at - a.at).map((r) => r.summary),
      empty: 'Rate a title 4 or 5 stars and it lands here.',
    },
    {
      id: 'watched',
      icon: Icon.Check,
      title: 'Watched',
      hint: 'Finished titles and episodes',
      items: d.history.filter((e) => e.progress.completed).map((e) => e.summary),
      empty: 'Titles you finish are kept here.',
    },
    ...lists.collections.map((c) => ({ id: `c:${c.id}`, icon: Icon.List, title: c.name, hint: 'Your collection', items: c.items, empty: 'Add titles with the Collection button on a title page.', collection: true })),
  ]
  const filtered = isFiltered(filters)

  const tools = <FilterBar value={filters} onApply={setFilters} genres={genreChoices} inputId="lib-search" placeholder="Search" order="library" />

  const cards = (s: Shelf, items: MediaSummary[]) => items.map((m) => <WideCard key={titleKey(m)} item={m} progress={s.progress?.get(titleKey(m))} />)
  const shelfHead = (s: Shelf, count: number, action: ReactNode, expanded = false) => (
    <div className="shelf-head">
      <span className="shelf-ico" aria-hidden="true"><s.icon /></span>
      <h2 id={`shelf-${s.id}`}>{s.title}</h2>
      {expanded && <span className="count">{count}</span>}
      {expanded && <span className="hint">{s.hint}</span>}
      <span className="grow" />
      {action}
    </div>
  )

  // ── one shelf, opened in full
  const shelf = open ? shelves.find((s) => s.id === open) : undefined
  if (open && shelf) {
    const items = shelf.items.filter(keep)
    const hist = d.history
      .filter((e) => keep(e.summary))
      .filter((e) => status === 'all' || (status === 'watched') === e.progress.completed)
    return (
      <>
        <button className="shelf-back" onClick={() => setOpen(null)}><Icon.ChevronLeft /> All shelves</button>
        {head(null)}
        {tools}
        {shelfHead(
          shelf,
          shelf.id === 'watched' ? hist.length : items.length,
          shelf.collection && (
            <button className="btn sm ghost pill" onClick={() => { deleteCollection(shelf.id.slice(2)); setOpen(null); toast('ok', `Deleted “${shelf.title}”`) }}>
              <Icon.Trash /> Delete collection
            </button>
          ),
          true,
        )}
        {shelf.id === 'watched' ? (
          <>
            <div className="seg" role="group" aria-label="Watched status" style={{ marginBottom: 16 }}>
              {([['watched', 'Finished'], ['progress', 'In progress'], ['all', 'All history']] as const).map(([v, l]) => (
                <button key={v} className={status === v ? 'active' : ''} aria-pressed={status === v} onClick={() => setStatus(v)}>{l}</button>
              ))}
            </div>
            {hist.length === 0 ? <Empty title={filtered ? 'Nothing matches these filters' : 'No history yet'} /> : renderHistory(hist)}
          </>
        ) : items.length === 0 ? (
          <Empty title={filtered ? 'Nothing matches these filters' : `Nothing in ${shelf.title} yet`}>{!filtered && shelf.empty}</Empty>
        ) : (
          <div className="wide-grid">{cards(shelf, items)}</div>
        )}
      </>
    )
  }

  return (
    <>
      {head(null)}
      {tools}
      {shelves.map((s) => {
        const items = s.items.filter(keep)
        if (filtered && items.length === 0) return null
        return (
          <section className="section" key={s.id} aria-labelledby={`shelf-${s.id}`}>
            {shelfHead(
              s,
              items.length,
              <button className="see-all" onClick={() => setOpen(s.id)} aria-label={`Explore all of ${s.title}`}>Explore All <Icon.ChevronRight /></button>,
            )}
            {items.length === 0 ? <div className="shelf-empty">{s.empty}</div> : <Row className="wide-row">{cards(s, items.slice(0, 12))}</Row>}
          </section>
        )
      })}
      {filtered && shelves.every((s) => s.items.filter(keep).length === 0) && <Empty title="Nothing in your library matches">Try another name, or clear the filters.</Empty>}
      <section className="section">
        <div className="shelf-head"><h2>New collection</h2><span className="hint">Group titles your way</span></div>
        <form
          className="new-collection"
          onSubmit={(e) => {
            e.preventDefault()
            if (!newName.trim()) return
            createCollection(newName)
            toast('ok', `Created “${newName.trim()}”`)
            setNewName('')
          }}
        >
          <input className="input" value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="Collection name, like Sunday movies" aria-label="Collection name" maxLength={60} />
          <button className="btn pill primary" disabled={!newName.trim()}><Icon.Plus /> Create</button>
        </form>
      </section>
    </>
  )

  // A plain function, not a component: a component declared here would remount (and drop focus) on every keystroke.
  function renderHistory(entries: WatchEntry[]) {
    return (
      <div className="history-list">
        {entries.map((e) => {
          const videoId = e.progress.key.videoId || null
          const what = videoId ? 'this episode' : e.summary.name
          return (
            <div key={`${e.summary.mediaType}/${e.summary.id}`} className="history-row">
              <Link className="history-item" to={titleHref(e.summary.mediaType, e.summary.id, e.summary.providerId)}>
                <div className="ph" style={{ overflow: 'hidden', position: 'relative' }}><Art src={e.summary.poster} alt="" fallback="" /></div>
                <div style={{ minWidth: 0 }}>
                  <div style={{ fontWeight: 650 }}>{e.summary.name}</div>
                  <div className="muted" style={{ fontSize: 12.5 }}>
                    {e.videoTitle ? `${e.videoTitle} · ` : ''}
                    {e.progress.completed ? 'Watched' : `${fmtTime(e.progress.positionMs)} of ${fmtTime(e.progress.durationMs)}`}
                  </div>
                </div>
                <div className="faint" style={{ fontSize: 12.5, display: 'flex', gap: 8, alignItems: 'center' }}>
                  {e.progress.completed && <Icon.Check width={16} style={{ color: 'var(--ok)' }} />}
                  {fmtDate(e.progress.updatedAt, false)}
                </div>
              </Link>
              <div className="row-actions">
                <button
                  className="icon-btn"
                  title={`Correct where ${what} was left`}
                  aria-label={`Correct where ${what} was left`}
                  onClick={() => {
                    setFixing(`${e.summary.id}|${videoId ?? ''}`)
                    setFixText(fmtTime(e.progress.positionMs))
                  }}
                >
                  <Icon.Clock />
                </button>
                <button
                  className="icon-btn"
                  title={e.progress.completed ? `Mark ${what} as not watched` : `Mark ${what} as watched`}
                  aria-label={e.progress.completed ? `Mark ${what} as not watched` : `Mark ${what} as watched`}
                  onClick={() => run(() => api.setWatched(e.summary.mediaType, e.summary.id, videoId, !e.progress.completed), e.progress.completed ? 'Marked as not watched' : 'Marked as watched')}
                >
                  <Icon.Check />
                </button>
                <button
                  className="icon-btn"
                  title={`Remove ${e.summary.name} from history`}
                  aria-label={`Remove ${e.summary.name} from history`}
                  onClick={() => run(() => api.removeFromHistory(e.summary.mediaType, e.summary.id, null), 'Removed from history')}
                >
                  <Icon.Trash />
                </button>
              </div>
              {fixing === `${e.summary.id}|${videoId ?? ''}` && (
                <form
                  style={{ display: 'flex', gap: 8, alignItems: 'center', padding: '8px 4px', flexWrap: 'wrap', flexBasis: '100%' }}
                  onSubmit={(ev) => {
                    ev.preventDefault()
                    const ms = parseClock(fixText)
                    if (ms === null) return toast('error', 'Enter a time like 42:10 or 1:05:30')
                    setFixing(null)
                    run(() => api.setPosition(e.summary.mediaType, e.summary.id, videoId, ms), 'Position corrected')
                  }}
                  onKeyDown={(ev) => ev.key === 'Escape' && setFixing(null)}
                >
                  <label htmlFor="fix-position" className="muted">Left off at</label>
                  <input id="fix-position" className="input" style={{ width: 120 }} value={fixText} onChange={(ev) => setFixText(ev.target.value)} autoFocus />
                  <span className="faint">of {fmtTime(e.progress.durationMs)}</span>
                  <button className="btn sm primary">Save</button>
                  <button type="button" className="btn sm ghost" onClick={() => setFixing(null)}>Cancel</button>
                </form>
              )}
            </div>
          )
        })}
      </div>
    )
  }
}

/** `42:10`, `1:05:30` or a plain number of minutes, as milliseconds; null if it isn't a time. */
function parseClock(text: string): number | null {
  const parts = text.trim().split(':')
  if (parts.length > 3 || parts.some((p) => !/^\d+$/.test(p))) return null
  const [a = 0, b = 0, c = 0] = parts.map(Number)
  const seconds = parts.length === 1 ? a * 60 : parts.length === 2 ? a * 60 + b : a * 3600 + b * 60 + c
  return seconds * 1000
}
