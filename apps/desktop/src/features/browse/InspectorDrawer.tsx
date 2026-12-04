import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Link } from 'react-router-dom'
import { Check, ExternalLink, Play, Plus, X } from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { api } from '../../services/api'
import { useAsync } from '../../app/state'
import { useSelection } from '../../app/selection'
import { useDetails } from '../../services/detailsCache'
import { useArtwork } from '../../services/artwork'
import { episodeLabel, titleHref, typeLabel } from '../../services/format'
import type { MediaSummary, PlayableRef, Video } from '../../services/types'
import { Art } from '../../components/ui'
import { useFocusTrap } from '../../components/a11y'
import { RateButton, useSaved } from '../../components/TitleActions'
import { SourcesDrawer } from '../details/SourcesDrawer'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent'
const PILL = 'rounded-full border border-white/[0.12] bg-white/[0.06] px-3 py-1 text-[12.5px] text-ink-2'

/**
 * The on-demand details slide-over. It stays out of the way until a title is picked (a card, or "Details" on the
 * stage); then a frosted glass panel slides in from the right with the synopsis, credits, sources and episodes, and
 * the page behind it stays put. Esc, the scrim and the close button all dismiss it.
 */
export function InspectorDrawer() {
  const { selected, open, close } = useSelection()
  if (!open || !selected) return null
  return createPortal(<Drawer key={`${selected.providerId}|${selected.mediaType}|${selected.id}`} item={selected} onClose={close} />, document.body)
}

function Drawer({ item, onClose }: { item: MediaSummary; onClose: () => void }) {
  const nav = useNavigate()
  const panel = useRef<HTMLElement>(null)
  useFocusTrap(panel)
  const details = useDetails(item)
  const d = details.data?.details
  const saved = useSaved(item, details.data?.favorite, true)
  const providers = useAsync(() => api.providers().catch(() => []), [])
  const [sources, setSources] = useState<{ target: PlayableRef; title: string; subtitle?: string } | null>(null)
  const bg = details.settled ? (d?.background ?? item.poster ?? null) : null
  const tint = useArtwork(bg, true).tint

  useEffect(() => {
    if (sources) return
    const h = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [onClose, sources])

  const genres = (d?.genres?.length ? d.genres : item.genres).slice(0, 4)
  const summary = d?.description ?? item.description
  const directors = d?.directors ?? []
  const cast = (d?.cast ?? []).slice(0, 10)
  const provider = providers.data?.find((p) => p.manifest.id === item.providerId)?.manifest.name
  const enabled = providers.data?.filter((p) => p.enabled).length ?? 0
  const href = titleHref(item.mediaType, item.id, item.providerId)
  const target: PlayableRef = { mediaType: item.mediaType, id: item.id }

  const seasons = useMemo(() => {
    const by = new Map<number, Video[]>()
    for (const v of d?.videos ?? []) by.set(v.season ?? 0, [...(by.get(v.season ?? 0) ?? []), v])
    return [...by.entries()].sort((a, b) => a[0] - b[0])
  }, [d?.videos])
  const [season, setSeason] = useState<number | null>(null)
  const activeSeason = season ?? seasons.find(([s]) => s > 0)?.[0] ?? seasons[0]?.[0] ?? null
  const episodes = seasons.find(([s]) => s === activeSeason)?.[1] ?? []

  return (
    <div className="fixed inset-0 z-[200] animate-[scrim-in_200ms_ease-out_both]" role="presentation">
      <div className="absolute inset-0 bg-black/45 backdrop-blur-[3px]" onMouseDown={onClose} aria-hidden="true" />
      <aside
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-label={`Details for ${item.name}`}
        className="drawer-anim glass-panel absolute inset-y-0 right-0 flex w-[min(468px,94vw)] animate-[drawer-in_320ms_cubic-bezier(.2,.8,.2,1)_both] flex-col overflow-y-auto border-l border-white/[0.08]"
      >
        <div
          className="relative px-6 pb-5 pt-6"
          style={{ background: tint ? `radial-gradient(ellipse 90% 80% at 24% 24%, color-mix(in srgb, ${tint} 24%, transparent) 0%, transparent 72%)` : undefined }}
        >
          <button type="button" onClick={onClose} aria-label="Close details" className={`absolute right-4 top-4 flex h-9 w-9 items-center justify-center rounded-full border border-white/[0.12] bg-white/[0.06] text-white/90 transition-colors hover:bg-white/[0.14] ${FOCUS}`} autoFocus>
            <X className="h-4 w-4" />
          </button>
          <div className="flex items-start gap-4 pr-10">
            <div className="aspect-[2/3] w-[112px] shrink-0 overflow-hidden rounded-xl border border-white/[0.14] bg-white/[0.04] shadow-[0_14px_32px_rgba(0,0,0,0.5)]">
              <Art src={item.poster} alt="" fallback={item.name} />
            </div>
            <div className="min-w-0 flex-1 pt-0.5">
              <p className="text-[11px] font-semibold uppercase tracking-[0.18em] text-muted">{typeLabel(item.mediaType)}</p>
              <h2 className="mt-1 font-editorial text-balance text-[32px] font-normal leading-[1.02] tracking-[-0.01em] text-white">{item.name}</h2>
              <div className="num mt-2.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[12px] text-ink-2">
                {item.rating ? <span className="font-semibold text-white">★ {item.rating.toFixed(1)}</span> : null}
                {item.releaseInfo && <><span className="text-faint" aria-hidden="true">·</span><span>{item.releaseInfo}</span></>}
                {d?.runtime && <><span className="text-faint" aria-hidden="true">·</span><span>{d.runtime}</span></>}
              </div>
              {genres.length > 0 && <p className="mt-2 text-xs text-muted">{genres.join(' · ')}</p>}
            </div>
          </div>
          <div className="mt-5 flex flex-wrap items-center gap-2.5">
            <button type="button" onClick={() => nav(`${href}${item.providerId ? '&' : '?'}play=1`)} className={`inline-flex h-10 items-center gap-2 rounded-full bg-[#F4F6FB] px-5 text-[13px] font-semibold text-[#090A0F] transition-colors hover:bg-white ${FOCUS}`}>
              <Play className="h-3.5 w-3.5 fill-current" aria-hidden="true" /> Play
            </button>
            <button type="button" onClick={() => void saved.toggle()} disabled={saved.busy} aria-pressed={saved.saved} className={`inline-flex h-10 items-center gap-1.5 rounded-full border border-white/[0.14] bg-white/[0.07] px-4 text-[13px] font-medium text-white transition-colors hover:bg-white/[0.14] ${FOCUS}`}>
              {saved.saved ? <><Check className="h-3.5 w-3.5" aria-hidden="true" />In library</> : <><Plus className="h-3.5 w-3.5" aria-hidden="true" />Add to library</>}
            </button>
            <RateButton item={item} />
            <Link to={href} onClick={onClose} className={`ml-auto inline-flex h-10 items-center gap-1.5 rounded-full px-3 text-[12.5px] font-medium text-muted transition-colors hover:text-white ${FOCUS}`}>
              Full page <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
            </Link>
          </div>
        </div>

        <div className="space-y-6 border-t border-white/[0.07] px-6 pb-10 pt-5">
          {summary && (
            <section aria-label="Synopsis">
              <h3 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">Synopsis</h3>
              <p className="mt-2 text-[13.5px] leading-[1.65] text-ink-2">{summary}</p>
            </section>
          )}
          {!details.settled && <p className="text-[12px] text-faint">Loading details…</p>}
          {directors.length > 0 && (
            <section aria-label="Director">
              <h3 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">{directors.length > 1 ? 'Directors' : 'Director'}</h3>
              <ul className="mt-2 flex list-none flex-wrap gap-2 p-0">{directors.map((p) => <li key={p}><Link to={`/search?q=${encodeURIComponent(p)}`} onClick={onClose} className={`${PILL} inline-block transition-colors hover:bg-white/[0.12] hover:text-white ${FOCUS}`}>{p}</Link></li>)}</ul>
            </section>
          )}
          {cast.length > 0 && (
            <section aria-label="Cast">
              <h3 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">Cast</h3>
              <ul className="mt-2 flex list-none flex-wrap gap-2 p-0">{cast.map((p) => <li key={p}><Link to={`/search?q=${encodeURIComponent(p)}`} onClick={onClose} className={`${PILL} inline-block transition-colors hover:bg-white/[0.12] hover:text-white ${FOCUS}`}>{p}</Link></li>)}</ul>
            </section>
          )}

          <section aria-label="Sources">
            <h3 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">Sources</h3>
            <div className="mt-2 flex items-center justify-between gap-3 rounded-xl border border-white/[0.09] bg-white/[0.04] px-4 py-3">
              <div className="min-w-0">
                <p className="truncate text-[13px] font-medium text-white">{provider ?? 'Your add-ons'}</p>
                <p className="num text-[11.5px] text-muted">{enabled > 0 ? `${enabled} add-on${enabled === 1 ? '' : 's'} on` : 'No add-ons on'}</p>
              </div>
              {item.mediaType !== 'series' && (
                <button type="button" onClick={() => setSources({ target, title: item.name, subtitle: item.releaseInfo ?? undefined })} className={`shrink-0 rounded-full border border-white/[0.14] bg-white/[0.07] px-4 py-1.5 text-[12.5px] font-medium text-white transition-colors hover:bg-white/[0.14] ${FOCUS}`}>
                  Find sources
                </button>
              )}
            </div>
          </section>

          {seasons.length > 0 && item.mediaType === 'series' && (
            <section aria-label="Episodes">
              <h3 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">Episodes</h3>
              {seasons.length > 1 && (
                <div className="chips-scroll mt-2 flex gap-2 overflow-x-auto" role="tablist" aria-label="Season">
                  {seasons.map(([s]) => (
                    <button key={s} type="button" role="tab" aria-selected={s === activeSeason} onClick={() => setSeason(s)} className={`num shrink-0 rounded-full border px-3.5 py-1 text-[12px] font-medium transition-colors ${FOCUS} ${s === activeSeason ? 'border-accent bg-accent/15 text-white' : 'border-white/[0.12] text-muted hover:text-white'}`}>
                      {s === 0 ? 'Specials' : `Season ${s}`}
                    </button>
                  ))}
                </div>
              )}
              <ul className="mt-3 list-none space-y-1.5 p-0">
                {episodes.map((v) => (
                  <li key={v.id} className="flex items-center gap-3 rounded-xl border border-white/[0.07] bg-white/[0.03] px-3 py-2.5">
                    <span className="num w-[52px] shrink-0 text-[11.5px] text-muted">{episodeLabel(v.season, v.episode) ?? '—'}</span>
                    <span className="min-w-0 flex-1 truncate text-[13px] text-ink-2">{v.title}</span>
                    <button type="button" onClick={() => setSources({ target: { mediaType: 'series', id: item.id, videoId: v.id }, title: item.name, subtitle: `${episodeLabel(v.season, v.episode) ?? ''} ${v.title}`.trim() })} className={`shrink-0 rounded-full border border-white/[0.12] px-3 py-1 text-[12px] font-medium text-white transition-colors hover:bg-white/[0.12] ${FOCUS}`}>
                      Sources
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          )}
        </div>
      </aside>
      {sources && <SourcesDrawer target={sources.target} title={sources.title} subtitle={sources.subtitle} onClose={() => setSources(null)} />}
    </div>
  )
}
