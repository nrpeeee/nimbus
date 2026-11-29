import { useState, type ReactElement } from 'react'
import { Link } from 'react-router-dom'
import { api } from '../../services/api'
import { fmtDate, fmtTime, titleHref } from '../../services/format'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { Art, Empty, ErrorNotice, PosterCard, SkeletonGrid } from '../../components/ui'
import { onTabKeys } from '../../components/a11y'
import * as Icon from '../../components/Icons'

type Tab = 'continue' | 'favorites' | 'history'
type Kind = 'all' | 'movie' | 'series'
type Status = 'all' | 'watched' | 'progress'
type Sort = 'recent' | 'name'

/** Narrow a list by what the user typed and the kind of title. Matching ignores case. */
export function matches(name: string, mediaType: string, text: string, kind: Kind) {
  return (kind === 'all' || mediaType === kind) && (!text.trim() || name.toLowerCase().includes(text.trim().toLowerCase()))
}

export function LibraryPage() {
  const lib = useAsync(() => api.library(), [])
  const [tab, setTab] = useState<Tab>('continue')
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
  useAppEvents((e) => e.kind === 'libraryChanged' && lib.reload())
  // Correcting a saved position: which row is being edited, and what was typed.
  const [fixing, setFixing] = useState<string | null>(null)
  const [fixText, setFixText] = useState('')

  if (lib.loading && !lib.data)
    return (
      <>
        <div className="page-head"><div><h1>Library</h1><p>Stored on this device. Works offline.</p></div></div>
        <SkeletonGrid count={12} />
      </>
    )
  if (lib.error) return <ErrorNotice error={lib.error} onRetry={lib.reload} />
  const d = lib.data!
  const tabs: { id: Tab; label: string; count: number }[] = [
    { id: 'continue', label: 'Continue watching', count: d.continueWatching.length },
    { id: 'favorites', label: 'Saved', count: d.favorites.length },
    { id: 'history', label: 'History', count: d.history.length },
  ]

  const byName = <T extends { name: string }>(xs: T[]) => (sort === 'name' ? xs.slice().sort((a, b) => a.name.localeCompare(b.name)) : xs)
  const cont = d.continueWatching.filter((e) => matches(e.summary.name, e.summary.mediaType, text, kind))
  const saved = byName(d.favorites.filter((m) => matches(m.name, m.mediaType, text, kind)))
  const hist = d.history
    .filter((e) => matches(e.summary.name, e.summary.mediaType, text, kind))
    .filter((e) => status === 'all' || (status === 'watched') === e.progress.completed)
  const filtered = text.trim() !== '' || kind !== 'all' || (tab === 'history' && status !== 'all')
  const none = (total: number, empty: ReactElement) => (total > 0 && filtered ? <Empty title="Nothing matches these filters" /> : empty)

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Library</h1>
          <p>Stored on this device. Works offline.</p>
        </div>
      </div>
      <div className="tabs" role="tablist" aria-label="Library sections" onKeyDown={onTabKeys}>
        {tabs.map((t) => (
          <button key={t.id} role="tab" tabIndex={tab === t.id ? 0 : -1} aria-selected={tab === t.id} className={`tab${tab === t.id ? ' active' : ''}`} onClick={() => setTab(t.id)}>
            {t.label} <span className="count">{t.count}</span>
          </button>
        ))}
      </div>

      <div className="lib-filters" role="group" aria-label="Filter the library">
        <input type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder="Filter by name" aria-label="Filter by name" />
        <div className="seg" role="group" aria-label="Kind">
          {([['all', 'All'], ['movie', 'Movies'], ['series', 'Series']] as const).map(([v, l]) => (
            <button key={v} className={kind === v ? 'active' : ''} aria-pressed={kind === v} onClick={() => setKind(v)}>{l}</button>
          ))}
        </div>
        {tab === 'history' && (
          <div className="seg" role="group" aria-label="Watched status">
            {([['all', 'Any'], ['watched', 'Watched'], ['progress', 'In progress']] as const).map(([v, l]) => (
              <button key={v} className={status === v ? 'active' : ''} aria-pressed={status === v} onClick={() => setStatus(v)}>{l}</button>
            ))}
          </div>
        )}
        {tab === 'favorites' && (
          <div className="seg" role="group" aria-label="Sort">
            {([['recent', 'Newest first'], ['name', 'A–Z']] as const).map(([v, l]) => (
              <button key={v} className={sort === v ? 'active' : ''} aria-pressed={sort === v} onClick={() => setSort(v)}>{l}</button>
            ))}
          </div>
        )}
        {filtered && (
          <button className="btn sm ghost" onClick={() => { setText(''); setKind('all'); setStatus('all') }}>Clear filters</button>
        )}
      </div>

      {tab === 'continue' &&
        (cont.length === 0 ? (
          none(d.continueWatching.length, <Empty title="Nothing in progress">Start something and it'll appear here so you can pick up where you left off.</Empty>)
        ) : (
          <div className="grid">
            {cont.map((e) => (
              <PosterCard
                key={`${e.summary.mediaType}/${e.summary.id}`}
                item={e.summary}
                progress={e.progress}
                onRemove={() => api.hideFromContinue(e.summary.id).then(lib.reload).catch(() => toast('error', 'Could not update'))}
              />
            ))}
          </div>
        ))}

      {tab === 'favorites' &&
        (saved.length === 0 ? (
          none(d.favorites.length, <Empty title="No saved titles">Use “Add to library” on any title to keep it here.</Empty>)
        ) : (
          <div className="grid">{saved.map((m) => <PosterCard key={`${m.mediaType}/${m.id}`} item={m} />)}</div>
        ))}

      {tab === 'history' &&
        (hist.length === 0 ? (
          none(d.history.length, <Empty title="No history yet" />)
        ) : (
          <div className="history-list">
            {hist.map((e) => {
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
                      style={{ display: 'flex', gap: 8, alignItems: 'center', padding: '8px 4px', flexWrap: 'wrap' }}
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
        ))}
    </>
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
