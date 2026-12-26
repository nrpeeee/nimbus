import { useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { Bookmark, Check, Clock, History, Play, Trash2, X } from 'lucide-react'
import { api } from '../../services/api'
import { episodeLine, fmtDate, fmtRemaining, fmtTime, pct, playHref, titleHref } from '../../services/format'
import type { WatchEntry } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { useDetails } from '../../services/detailsCache'
import { Art, ErrorNotice, GRID, PosterCard, SkeletonGrid } from '../../components/ui'
import { BTN_GHOST_SM, BTN_PRIMARY_SM, PAGE_SUB, PAGE_TITLE } from '../../components/glass'
import { SearchField, Segmented, TextField } from '../../components/controls'

type Kind = 'all' | 'movie' | 'series'
type Status = 'all' | 'watched' | 'progress'
type Sort = 'recent' | 'name'

/** Narrow a list by what the user typed and the kind of title. Matching ignores case. */
export function matches(name: string, mediaType: string, text: string, kind: Kind) {
  return (kind === 'all' || mediaType === kind) && (!text.trim() || name.toLowerCase().includes(text.trim().toLowerCase()))
}

const ICON_BTN =
  'flex h-8 w-8 flex-none cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.08] hover:text-pearl nimbus-focus'

function Section({ title, count, tools, children }: { title: string; count: number; tools?: ReactNode; children: ReactNode }) {
  return (
    <section aria-label={title} className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="text-base font-medium text-pearl">
          {title} <span className="ml-1 text-[13px] font-normal tabular-nums text-muted">{count}</span>
        </h2>
        {tools}
      </div>
      {children}
    </section>
  )
}

function Quiet({ icon, title, children }: { icon?: ReactNode; title?: string; children: ReactNode }) {
  return (
    <div className="rounded-xl px-6 py-8 text-center nimbus-glass">
      {icon && <div className="mx-auto mb-3 flex justify-center text-muted">{icon}</div>}
      {title && <p className="text-sm font-medium text-pearl">{title}</p>}
      <p className={`text-[13px] text-muted ${title ? 'mt-1' : ''}`}>{children}</p>
    </div>
  )
}

/** A Continue watching entry as the design's progress row: still, title, time left, bar, resume and remove. */
function ProgressRow({ entry, onHide }: { entry: WatchEntry; onHide: () => void }) {
  const { summary: s, progress: p } = entry
  // The episode's own still for a series, the backdrop for a movie, the poster when neither exists.
  const details = useDetails(s)
  const d = details.data?.details
  const video = s.mediaType === 'series' ? d?.videos.find((v) => v.id === p.key.videoId) : undefined
  const image = details.settled ? (video?.thumbnail ?? d?.background ?? s.poster ?? null) : undefined
  const episode = episodeLine(video) ?? entry.videoTitle
  const left = p.durationMs > 0 ? fmtRemaining(p.positionMs, p.durationMs) : null
  const href = titleHref(s.mediaType, s.id, s.providerId)
  return (
    <div className="group relative flex items-center gap-3 overflow-hidden rounded-xl p-2 pr-3 nimbus-glass">
      <Link to={href} tabIndex={-1} aria-hidden="true" className="relative aspect-video w-24 shrink-0 overflow-hidden rounded">
        {image === undefined ? <div className="absolute inset-0 bg-white/[0.05]" /> : <Art src={image} alt="" fallback="" seed={`${s.mediaType}/${s.id}`} position="object-[50%_22%]" />}
      </Link>
      <div className="min-w-0 flex-1">
        <Link to={href} data-nav className="block truncate rounded text-sm font-medium text-pearl hover:underline nimbus-focus">
          {s.name}
        </Link>
        <p className="mt-0.5 truncate text-xs tabular-nums text-muted">{[episode, left].filter(Boolean).join(' · ') || ' '}</p>
        <div className="absolute inset-x-0 bottom-0 h-0.5 bg-white/10" aria-hidden="true">
          <div className="h-full bg-accent" style={{ width: `${pct(p.positionMs, p.durationMs)}%` }} />
        </div>
      </div>
      <button type="button" data-nav onClick={onHide} aria-label={`Remove ${s.name} from Continue watching`} title="Remove from Continue watching" className={ICON_BTN}>
        <X className="h-4 w-4" aria-hidden="true" />
      </button>
      <Link
        to={playHref(href)}
        data-nav
        aria-label={`Resume ${s.name}${left ? `, ${left}` : ''}`}
        className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-pearl text-canvas transition-colors hover:bg-white nimbus-focus"
      >
        <Play className="ml-0.5 h-4 w-4 fill-canvas" aria-hidden="true" />
      </Link>
    </div>
  )
}

/** `42:10`, `1:05:30` or a plain number of minutes, as milliseconds; null if it isn't a time. */
function parseClock(text: string): number | null {
  const parts = text.trim().split(':')
  if (parts.length > 3 || parts.some((p) => !/^\d+$/.test(p))) return null
  const [a = 0, b = 0, c = 0] = parts.map(Number)
  const seconds = parts.length === 1 ? a * 60 : parts.length === 2 ? a * 60 + b : a * 3600 + b * 60 + c
  return seconds * 1000
}

export function LibraryPage() {
  const lib = useAsync(() => api.library(), [])
  const [text, setText] = useState('')
  const [kind, setKind] = useState<Kind>('all')
  const [status, setStatus] = useState<Status>('all')
  const [sort, setSort] = useState<Sort>('recent')
  const toast = useToast()
  const run = (f: () => Promise<unknown>, ok: string) =>
    f().then(
      () => toast('ok', ok),
      (e) => toast('error', (e as { message?: string })?.message ?? 'That did not work'),
    )
  useAppEvents((e) => (e.kind === 'libraryChanged' || e.kind === 'progressChanged') && lib.reload())
  // Correcting a saved position: which row is being edited, and what was typed.
  const [fixing, setFixing] = useState<string | null>(null)
  const [fixText, setFixText] = useState('')
  // Closing the form hands focus back to the button that opened it.
  const fixOpener = useRef<HTMLButtonElement | null>(null)
  const closeFix = () => {
    setFixing(null)
    fixOpener.current?.focus()
  }

  const header = (
    <header className="flex flex-col justify-between gap-4 xl:flex-row xl:items-end">
      <div>
        <h1 className={PAGE_TITLE}>Library</h1>
        <p className={PAGE_SUB}>Watchlist, progress and history, stored on this device</p>
      </div>
      {lib.data && (
        <div role="group" aria-label="Filter the library" className="flex flex-wrap items-center gap-2">
          <SearchField value={text} onChange={setText} label="Filter by name" placeholder="Filter by name" className="w-56" />
          <Segmented label="Kind" value={kind} onChange={setKind} options={[['all', 'All'], ['movie', 'Movies'], ['series', 'Series']] as const} />
          {(text.trim() !== '' || kind !== 'all' || status !== 'all') && (
            <button type="button" data-nav className={BTN_GHOST_SM} onClick={() => (setText(''), setKind('all'), setStatus('all'))}>
              Clear filters
            </button>
          )}
        </div>
      )}
    </header>
  )

  if (lib.loading && !lib.data)
    return (
      <div className="space-y-8 pb-8">
        {header}
        <SkeletonGrid count={10} />
      </div>
    )
  if (lib.error) return <ErrorNotice error={lib.error} onRetry={lib.reload} />
  const d = lib.data!

  const filtered = text.trim() !== '' || kind !== 'all'
  const byName = <T extends { name: string }>(xs: T[]) => (sort === 'name' ? xs.slice().sort((a, b) => a.name.localeCompare(b.name)) : xs)
  const cont = d.continueWatching.filter((e) => matches(e.summary.name, e.summary.mediaType, text, kind))
  const saved = byName(d.favorites.filter((m) => matches(m.name, m.mediaType, text, kind)))
  const hist = d.history
    .filter((e) => matches(e.summary.name, e.summary.mediaType, text, kind))
    .filter((e) => status === 'all' || (status === 'watched') === e.progress.completed)
  const noMatch = <Quiet>Nothing here matches these filters</Quiet>

  return (
    <div className="space-y-8 pb-8">
      {header}

      <Section title="Continue watching" count={cont.length}>
        {cont.length === 0 ? (
          filtered && d.continueWatching.length > 0 ? noMatch : <Quiet>Nothing in progress. Titles you start appear here.</Quiet>
        ) : (
          <div className="grid grid-cols-1 gap-2 lg:grid-cols-2">
            {cont.map((e) => (
              <ProgressRow
                key={`${e.summary.mediaType}/${e.summary.id}`}
                entry={e}
                onHide={() => api.hideFromContinue(e.summary.id).then(lib.reload).catch(() => toast('error', 'Could not update'))}
              />
            ))}
          </div>
        )}
      </Section>

      <Section
        title="Watchlist"
        count={saved.length}
        tools={d.favorites.length > 1 && <Segmented label="Sort" value={sort} onChange={setSort} options={[['recent', 'Newest first'], ['name', 'A–Z']] as const} />}
      >
        {saved.length === 0 ? (
          filtered && d.favorites.length > 0 ? (
            noMatch
          ) : (
            <Quiet icon={<Bookmark className="h-5 w-5" aria-hidden="true" />} title="Your watchlist is empty">
              Use “Add to Library” on any title to keep it here
            </Quiet>
          )
        ) : (
          <div className={GRID.poster}>
            {saved.map((m) => (
              <PosterCard
                key={`${m.mediaType}/${m.id}`}
                item={m}
                shape="poster"
                fill
                removeLabel="Remove from Watchlist"
                onRemove={() => run(() => api.setFavorite(m.mediaType, m.id, false), `Removed ${m.name} from your Library`)}
              />
            ))}
          </div>
        )}
      </Section>

      <Section
        title="History"
        count={hist.length}
        tools={d.history.length > 0 && <Segmented label="Watched status" value={status} onChange={setStatus} options={[['all', 'Any'], ['watched', 'Watched'], ['progress', 'In progress']] as const} />}
      >
        {hist.length === 0 ? (
          (filtered || status !== 'all') && d.history.length > 0 ? (
            noMatch
          ) : (
            <Quiet icon={<History className="h-5 w-5" aria-hidden="true" />}>No history yet. Titles you watch are listed here.</Quiet>
          )
        ) : (
          <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-xl nimbus-glass">
            {hist.map((e) => {
              const videoId = e.progress.key.videoId || null
              const what = videoId ? 'this episode' : e.summary.name
              const rowKey = `${e.summary.mediaType}/${e.summary.id}|${videoId ?? ''}`
              return (
                <li key={rowKey} className="transition-colors hover:bg-white/[0.03]">
                  <div className="flex items-center gap-3 px-3 py-2">
                    <Link
                      to={titleHref(e.summary.mediaType, e.summary.id, e.summary.providerId)}
                      data-nav
                      className="flex min-w-0 flex-1 items-center gap-3 rounded-lg nimbus-focus focus-visible:outline-offset-[-2px]!"
                    >
                      <span className="relative aspect-[2/3] w-7 shrink-0 overflow-hidden rounded">
                        <Art src={e.summary.poster} alt="" fallback="" seed={`${e.summary.mediaType}/${e.summary.id}`} />
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-sm font-medium text-pearl">{e.summary.name}</span>
                        <span className="block truncate text-xs tabular-nums text-muted">
                          {e.videoTitle ? `${e.videoTitle} · ` : ''}
                          {e.progress.completed ? 'Watched' : `${fmtTime(e.progress.positionMs)} of ${fmtTime(e.progress.durationMs)}`}
                        </span>
                      </span>
                      <span className="hidden shrink-0 items-center gap-2 text-xs text-muted sm:flex">
                        {e.progress.completed && <Check className="h-4 w-4 text-ok" aria-label="Watched" />}
                        {fmtDate(e.progress.updatedAt, false)}
                      </span>
                    </Link>
                    <div className="flex shrink-0 items-center gap-1">
                      <button
                        type="button"
                        data-nav
                        className={ICON_BTN}
                        title={`Correct where ${what} was left`}
                        aria-label={`Correct where ${what} was left`}
                        aria-expanded={fixing === rowKey}
                        onClick={(ev) => {
                          fixOpener.current = ev.currentTarget
                          setFixing(rowKey)
                          setFixText(fmtTime(e.progress.positionMs))
                        }}
                      >
                        <Clock className="h-4 w-4" aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        data-nav
                        className={ICON_BTN}
                        title={e.progress.completed ? `Mark ${what} as not watched` : `Mark ${what} as watched`}
                        aria-label={e.progress.completed ? `Mark ${what} as not watched` : `Mark ${what} as watched`}
                        onClick={() =>
                          run(
                            () => api.setWatched(e.summary.mediaType, e.summary.id, videoId, !e.progress.completed),
                            e.progress.completed ? 'Marked as not watched' : 'Marked as watched',
                          )
                        }
                      >
                        <Check className={`h-4 w-4 ${e.progress.completed ? 'text-ok' : ''}`} aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        data-nav
                        className={`${ICON_BTN} hover:text-danger`}
                        title={`Remove ${what} from history`}
                        aria-label={`Remove ${what} from history`}
                        onClick={() => run(() => api.removeFromHistory(e.summary.mediaType, e.summary.id, videoId), 'Removed from history')}
                      >
                        <Trash2 className="h-4 w-4" aria-hidden="true" />
                      </button>
                    </div>
                  </div>
                  {fixing === rowKey && (
                    <form
                      className="flex flex-wrap items-center gap-2 border-t border-white/[0.06] px-4 py-3 text-sm"
                      onSubmit={(ev) => {
                        ev.preventDefault()
                        const ms = parseClock(fixText)
                        if (ms === null) return toast('error', 'Enter a time like 42:10 or 1:05:30')
                        closeFix()
                        run(() => api.setPosition(e.summary.mediaType, e.summary.id, videoId, ms), 'Position corrected')
                      }}
                      onKeyDown={(ev) => ev.key === 'Escape' && closeFix()}
                    >
                      <label htmlFor="fix-position" className="text-muted">Left off at</label>
                      <TextField id="fix-position" className="w-28 tabular-nums" value={fixText} onChange={(ev) => setFixText(ev.target.value)} autoFocus />
                      <span className="text-muted">of {fmtTime(e.progress.durationMs)}</span>
                      <button className={BTN_PRIMARY_SM}>Save</button>
                      <button type="button" className={BTN_GHOST_SM} onClick={closeFix}>Cancel</button>
                    </form>
                  )}
                </li>
              )
            })}
          </ul>
        )}
      </Section>
    </div>
  )
}
