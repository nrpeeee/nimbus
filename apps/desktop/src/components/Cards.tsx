import { useEffect, useRef, useState, type RefObject } from 'react'
import { Link } from 'react-router-dom'
import type { MediaSummary } from '../services/types'
import { useDetails } from '../services/detailsCache'
import { fmtTime, pct, titleHref, typeLabel } from '../services/format'
import { ImdbBadge } from '../features/home/heroParts'
import { useSaved } from './TitleActions'
import { Art } from './ui'
import * as Icon from './Icons'

/** The + on a card: adds the title to the library (or takes it out), without opening it. */
export function QuickAdd({ item, known, lazy = false }: { item: MediaSummary; known?: boolean; lazy?: boolean }) {
  const saved = useSaved(item, known, lazy)
  return (
    <button
      className={`quick-add${saved.saved ? ' on' : ''}`}
      onClick={(e) => {
        e.preventDefault()
        e.stopPropagation()
        void saved.toggle()
      }}
      disabled={saved.busy}
      aria-pressed={saved.saved}
      aria-label={saved.saved ? `Remove ${item.name} from your library` : `Add ${item.name} to your library`}
      title={saved.saved ? 'In your library' : 'Add to library'}
    >
      {saved.saved ? <Icon.Check /> : <Icon.Plus />}
    </button>
  )
}

/** True once the element has come within reach of the window (and stays true). */
function useNear(ref: RefObject<HTMLElement | null>) {
  const [near, setNear] = useState(() => typeof IntersectionObserver === 'undefined')
  useEffect(() => {
    const el = ref.current
    if (near || !el) return
    const io = new IntersectionObserver((es) => es.some((e) => e.isIntersecting) && setNear(true), { rootMargin: '300px 600px' })
    io.observe(el)
    return () => io.disconnect()
  }, [near, ref])
  return near
}

/** How long a title is: the runtime of a movie, the number of seasons (or episodes) of a series. */
function lengthOf(d?: { runtime?: string | null; videos: { season?: number | null }[] }) {
  if (!d) return null
  if (d.videos.length === 0) return d.runtime ?? null
  const seasons = new Set(d.videos.map((v) => v.season ?? 0).filter((n) => n > 0)).size
  return seasons > 1 ? `${seasons} seasons` : `${d.videos.length} episode${d.videos.length > 1 ? 's' : ''}`
}

/**
 * A 16:9 card with everything on the artwork: the title and a + along the bottom, the IMDb score, year and length (and
 * time left, when started) under the title, and a progress bar on the bottom edge.
 */
export function WideCard({ item, progress, saved }: { item: MediaSummary; progress?: { positionMs: number; durationMs: number } | null; saved?: boolean }) {
  // Summaries carry no wide artwork, so each card asks for the title's details: only once it is near the screen, so a
  // Home of many long rows doesn't fetch hundreds of titles up front.
  const box = useRef<HTMLDivElement>(null)
  const near = useNear(box)
  const details = useDetails(near ? item : null)
  const d = details.data?.details
  const ready = near && details.settled
  const image = ready ? (d?.background ?? item.poster) : undefined
  return (
    <div className="wide-card" ref={box}>
      <div className="wide-art">
        <Link to={titleHref(item.mediaType, item.id, item.providerId)} className="wide-link" aria-label={item.name}>
          {ready ? <Art src={image} alt="" fallback={item.name} /> : <div className="skel cw-skel" aria-hidden="true" />}
        </Link>
        <div className="wide-over">
          <div className="wide-row1">
            <span className="wide-title">{item.name}</span>
            <QuickAdd item={item} known={saved ?? details.data?.favorite} />
          </div>
          <div className="wide-meta">
            <ImdbBadge rating={item.rating} compact />
            {[item.releaseInfo, lengthOf(d) ?? typeLabel(item.mediaType)].filter(Boolean).map((x) => <span key={x}>{x}</span>)}
            {progress && progress.durationMs > 0 && <span className="wide-left">{fmtTime(Math.max(0, progress.durationMs - progress.positionMs))} left</span>}
          </div>
        </div>
        {progress && progress.durationMs > 0 && (
          <div className="wide-progress" role="progressbar" aria-label="Watched" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct(progress.positionMs, progress.durationMs))}>
            <span style={{ width: `${pct(progress.positionMs, progress.durationMs)}%` }} />
          </div>
        )}
      </div>
    </div>
  )
}

function BentoCard({ item, shape, saved }: { item: MediaSummary; shape: 'big' | 'tall' | 'wide'; saved?: boolean }) {
  const details = useDetails(shape === 'tall' ? null : item)
  const d = details.data?.details
  const image = shape === 'tall' ? item.poster : details.settled ? (d?.background ?? item.poster) : undefined
  return (
    <div className={`bento-card ${shape}`}>
      <Link to={titleHref(item.mediaType, item.id, item.providerId)} className="bento-link" aria-label={item.name}>
        {shape !== 'tall' && !details.settled ? <div className="skel cw-skel" aria-hidden="true" /> : <Art src={image} alt="" fallback={item.name} />}
      </Link>
      <div className="bento-over">
        <div className="bento-text">
          <span className="bento-title">{item.name}</span>
          <TileMeta item={item} />
        </div>
        <QuickAdd item={item} known={saved ?? details.data?.favorite} lazy={shape === 'tall'} />
      </div>
    </div>
  )
}

/** The compact line under a card's title: IMDb score and year. */
export function TileMeta({ item }: { item: MediaSummary }) {
  if (!item.rating && !item.releaseInfo) return null
  return (
    <span className="tile-meta">
      <ImdbBadge rating={item.rating} compact />
      {item.releaseInfo && <span>{item.releaseInfo}</span>}
    </span>
  )
}

/**
 * A grid card with everything on the artwork (poster or wide, as the add-on sends it): title bottom-left, a round +
 * bottom-right, IMDb score and year under the title. `saved` comes from the library, so a big grid fetches nothing extra.
 */
export function PosterTile({ item, saved }: { item: MediaSummary; saved?: boolean }) {
  return (
    <div className={`tile ${item.posterShape === 'landscape' ? 'wide' : item.posterShape === 'square' ? 'square' : 'tall'}`}>
      <Link to={titleHref(item.mediaType, item.id, item.providerId)} className="tile-link" aria-label={item.name}>
        <Art src={item.poster} alt="" fallback={item.name} />
      </Link>
      <div className="tile-over">
        <div className="tile-text">
          <span className="tile-title">{item.name}</span>
          <TileMeta item={item} />
        </div>
        <QuickAdd item={item} known={saved} lazy />
      </div>
    </div>
  )
}

/**
 * The editorial grid that opens a page of results: one large card, one tall poster and two stacked wide cards, so the
 * page doesn't start as a wall of identical posters. Needs four titles; returns the ones it didn't use.
 */
export function Bento({ items, saved }: { items: MediaSummary[]; saved?: Set<string> }) {
  const [a, b, c, d] = items
  if (!a || !b || !c || !d) return null
  return (
    <section className="bento" aria-label="Featured results">
      <BentoCard item={a} shape="big" saved={saved?.has(a.id)} />
      <BentoCard item={b} shape="tall" saved={saved?.has(b.id)} />
      <BentoCard item={c} shape="wide" saved={saved?.has(c.id)} />
      <BentoCard item={d} shape="wide" saved={saved?.has(d.id)} />
    </section>
  )
}

/**
 * A ranked card: a large outlined number with the poster beside it, for a catalog that is already in popularity order.
 * The poster carries the same overlay as every other card.
 */
export function RankCard({ item, rank }: { item: MediaSummary; rank: number }) {
  return (
    <div className="rank-card">
      <span className="rank-num" aria-hidden="true">{rank}</span>
      <PosterTile item={item} />
    </div>
  )
}
