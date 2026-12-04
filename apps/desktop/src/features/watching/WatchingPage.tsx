import { useMemo, useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { Check, Clock } from 'lucide-react'
import { api } from '../../services/api'
import { fmtDate, fmtTime, titleHref } from '../../services/format'
import type { MediaSummary, Video, WatchEntry } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { useDetails } from '../../services/detailsCache'
import { Art, ErrorNotice, SkeletonRow } from '../../components/ui'
import { PlaybackCard } from '../../components/PlaybackCard'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent'
const href = (s: MediaSummary) => titleHref(s.mediaType, s.id, s.providerId)
const inOrder = (videos: Video[]) => [...videos].sort((a, b) => ((a.season || 99) - (b.season || 99)) || ((a.episode ?? 0) - (b.episode ?? 0)))

/** One series: this season's episodes as a strip. Done, in progress (partly filled), and still to come. */
function Timeline({ entry }: { entry: WatchEntry }) {
  const { summary: s, progress: p } = entry
  const nav = useNavigate()
  const details = useDetails(s)
  const d = details.data?.details
  const done = useMemo(() => new Map((details.data?.progress ?? []).map((x) => [x.key.videoId, x])), [details.data])
  const all = useMemo(() => inOrder(d?.videos ?? []), [d?.videos])
  const now = all.find((v) => v.id === p.key.videoId)
  const season = now?.season ?? all.find((v) => v.season)?.season ?? null
  const eps = all.filter((v) => v.season === season)
  if (!details.settled || eps.length === 0) return null
  const watched = eps.filter((v) => done.get(v.id)?.completed).length
  const next = eps.find((v) => !done.get(v.id)?.completed)
  const base = href(s)
  const go = (v: Video) => nav(`${base}${base.includes('?') ? '&' : '?'}play=1&v=${encodeURIComponent(v.id)}`)
  return (
    <div className="rounded-2xl border border-white/[0.08] bg-white/[0.03] p-4 sm:p-5">
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        <Link to={base} className={`font-editorial text-[22px] text-ink hover:underline ${FOCUS} rounded`}>{s.name}</Link>
        <span className="num text-[12px] text-muted">{season === 0 ? 'Specials' : `Season ${season}`} · {watched} of {eps.length} watched</span>
      </div>
      <div className="mt-3 h-[3px] overflow-hidden rounded-full bg-white/10" aria-hidden="true">
        <div className="h-full rounded-full bg-[linear-gradient(90deg,var(--accent),#B6C4FF)] shadow-[0_0_10px_var(--accent)]" style={{ width: `${(watched / eps.length) * 100}%` }} />
      </div>
      <ol className="mt-4 flex list-none flex-wrap gap-2 p-0" aria-label={`${s.name} episodes`}>
        {eps.map((v) => {
          const pr = done.get(v.id)
          const complete = !!pr?.completed
          const frac = pr && !complete && pr.durationMs > 0 ? Math.min(1, pr.positionMs / pr.durationMs) : 0
          const isNext = v.id === next?.id
          return (
            <li key={v.id}>
              <button
                type="button"
                onClick={() => go(v)}
                title={`${v.episode != null ? `E${v.episode} · ` : ''}${v.title}${complete ? ' (watched)' : frac ? ' (in progress)' : ''}`}
                aria-label={`Play episode ${v.episode ?? ''}: ${v.title}${complete ? ', watched' : ''}`}
                className={`num relative flex h-10 w-10 items-center justify-center overflow-hidden rounded-xl border text-[12px] font-medium transition-all hover:-translate-y-0.5 ${FOCUS} ${
                  complete ? 'border-accent/30 bg-accent/15 text-accent' : isNext ? 'border-accent bg-white/[0.08] text-ink shadow-[0_0_16px_-2px_var(--accent)]' : 'border-white/[0.12] text-muted hover:text-ink'
                }`}
              >
                {complete ? <Check className="h-4 w-4" aria-hidden="true" /> : v.episode ?? '·'}
                {frac > 0 && <span aria-hidden="true" className="absolute inset-x-0 bottom-0 h-[3px] bg-accent" style={{ width: `${frac * 100}%` }} />}
              </button>
            </li>
          )
        })}
      </ol>
      {next && <p className="num mt-3 text-[12px] text-muted">Up next: {next.episode != null ? `E${next.episode} · ` : ''}<span className="text-ink-2">{next.title}</span></p>}
    </div>
  )
}

const dayLabel = (iso: string) => {
  const d = new Date(iso)
  const days = Math.floor((new Date().setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 86400000)
  return days <= 0 ? 'Today' : days === 1 ? 'Yesterday' : days < 7 ? d.toLocaleDateString('en-US', { weekday: 'long' }) : fmtDate(d)
}

/** What's in progress as a deck of cards, series as episode timelines, then everything watched, newest first. */
export function WatchingPage() {
  const lib = useAsync(() => api.library(), [])
  const toast = useToast()
  const nav = useNavigate()
  const [shown, setShown] = useState(30)
  useAppEvents((e) => e.kind === 'libraryChanged' && lib.reload())
  const history = useMemo(() => [...(lib.data?.history ?? [])].sort((a, b) => +new Date(b.progress.updatedAt) - +new Date(a.progress.updatedAt)), [lib.data])
  const groups = useMemo(() => {
    const out: { label: string; items: WatchEntry[] }[] = []
    for (const e of history.slice(0, shown)) {
      const label = dayLabel(e.progress.updatedAt)
      const last = out[out.length - 1]
      if (last?.label === label) last.items.push(e)
      else out.push({ label, items: [e] })
    }
    return out
  }, [history, shown])

  const head = (
    <div className="page-head">
      <div>
        <h1>Up Next &amp; History</h1>
        <p>{lib.data ? `${lib.data.continueWatching.length} in progress · ${history.length} in your history` : ' '}</p>
      </div>
    </div>
  )
  if (lib.loading && !lib.data) return <>{head}<SkeletonRow wide count={3} /></>
  if (lib.error) return <ErrorNotice error={lib.error} onRetry={lib.reload} />
  const cw = lib.data!.continueWatching
  const series = cw.filter((e) => e.summary.mediaType === 'series')

  return (
    <>
      {head}
      <section aria-labelledby="up-next" className="mb-10">
        <h2 id="up-next" className="mb-4 font-editorial text-[26px] font-normal tracking-[-0.01em] text-ink">Up next</h2>
        {cw.length === 0 ? (
          <div className="rounded-2xl border border-white/[0.08] bg-white/[0.03] px-6 py-10 text-center">
            <p className="font-editorial text-[24px] text-ink">Nothing in progress</p>
            <p className="mx-auto mt-1 max-w-[44ch] text-[13.5px] text-muted">Start a movie or an episode and it waits for you here, with the time you have left.</p>
            <Link to="/" className="mt-5 inline-flex h-10 items-center rounded-full bg-[#F2F5FA] px-5 text-[13px] font-semibold text-[#090A0F]">Find something to watch</Link>
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-5 sm:grid-cols-2 xl:grid-cols-3">
            {cw.map((e) => (
              <PlaybackCard
                key={`${e.summary.mediaType}/${e.summary.id}`}
                entry={e}
                className="w-full"
                onOpen={() => nav(href(e.summary))}
                onHide={() => api.hideFromContinue(e.summary.id).then(lib.reload).catch(() => toast('error', 'Could not update'))}
              />
            ))}
          </div>
        )}
      </section>

      {series.length > 0 && (
        <section aria-labelledby="timelines" className="mb-10">
          <h2 id="timelines" className="mb-4 font-editorial text-[26px] font-normal tracking-[-0.01em] text-ink">Episode timelines</h2>
          <div className="space-y-4">{series.map((e) => <Timeline key={e.summary.id} entry={e} />)}</div>
        </section>
      )}

      <section aria-labelledby="history" className="mb-10">
        <h2 id="history" className="mb-4 font-editorial text-[26px] font-normal tracking-[-0.01em] text-ink">History</h2>
        {history.length === 0 ? (
          <p className="text-[13.5px] text-muted">Everything you watch is listed here.</p>
        ) : (
          <div className="space-y-6">
            {groups.map((g) => (
              <div key={g.label}>
                <h3 className="mb-2 text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">{g.label}</h3>
                <ul className="m-0 list-none space-y-1.5 p-0">
                  {g.items.map((e) => (
                    <li key={`${e.summary.mediaType}/${e.summary.id}/${e.progress.key.videoId}`}>
                      <Link to={href(e.summary)} className={`flex items-center gap-4 rounded-xl border border-white/[0.06] bg-white/[0.025] p-2.5 pr-4 transition-colors hover:bg-white/[0.06] ${FOCUS}`}>
                        <span className="block aspect-[2/3] w-9 shrink-0 overflow-hidden rounded-md bg-white/[0.05]"><Art src={e.summary.poster} alt="" fallback={e.summary.name} /></span>
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-[14px] font-medium text-ink">{e.summary.name}</span>
                          <span className="num block truncate text-[12px] text-muted">{e.videoTitle ? `${e.videoTitle} · ` : ''}{e.progress.completed ? 'Watched' : `${fmtTime(e.progress.positionMs)} of ${fmtTime(e.progress.durationMs)}`}</span>
                        </span>
                        {e.progress.completed ? <Check className="h-4 w-4 shrink-0 text-accent" aria-label="Watched" /> : <Clock className="h-4 w-4 shrink-0 text-faint" aria-label="In progress" />}
                      </Link>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
            {history.length > shown && (
              <button type="button" onClick={() => setShown((n) => n + 30)} className={`h-10 rounded-full border border-white/[0.14] bg-white/[0.06] px-6 text-[13px] font-medium text-ink hover:bg-white/[0.12] ${FOCUS}`}>Show more</button>
            )}
          </div>
        )}
      </section>
    </>
  )
}
