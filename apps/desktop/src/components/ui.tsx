import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { AlertTriangle, ChevronLeft, ChevronRight, Info, Play, Radio, RefreshCw, Star, X } from 'lucide-react'
import type { AppError, MediaSummary, PosterShape } from '../services/types'
import { isLiveType, pct, titleHref, typeLabel } from '../services/format'
import { NimbusLogo } from './NimbusLogo'
import { artUrl, loadedImages, rememberLoaded } from '../services/artwork'
import { BTN_GLASS_SM, BTN_ICON, SECTION_TITLE } from './glass'

/* ───────── status ───────── */

export function Spinner({ small }: { small?: boolean }) {
  return (
    <span
      role="status"
      aria-label="Loading"
      className={`inline-block animate-spin rounded-full border-2 border-white/15 border-t-accent ${small ? 'h-4 w-4' : 'h-7 w-7'}`}
    />
  )
}

export function Loading() {
  return (
    <div className="grid min-h-[40vh] place-items-center">
      <Spinner />
    </div>
  )
}

const NOTICE_TONE = {
  info: { box: 'nimbus-glass', icon: 'text-accent' },
  warn: { box: 'border border-warn/25 bg-warn/[0.08]', icon: 'text-warn' },
  error: { box: 'border border-danger/30 bg-danger/[0.08]', icon: 'text-danger' },
} as const

export function Notice({ kind = 'info', title, children, actions }: { kind?: 'info' | 'warn' | 'error'; title?: string; children?: ReactNode; actions?: ReactNode }) {
  const I = kind === 'info' ? Info : AlertTriangle
  const tone = NOTICE_TONE[kind]
  return (
    <div className={`flex gap-3 rounded-xl p-4 text-sm text-mist ${tone.box}`} role={kind === 'error' ? 'alert' : undefined}>
      <I className={`mt-0.5 h-4 w-4 flex-none ${tone.icon}`} aria-hidden="true" />
      <div className="min-w-0 flex-1">
        {title && <strong className="mb-0.5 block font-medium text-pearl">{title}</strong>}
        {children}
        {actions && <div className="mt-3 flex flex-wrap gap-2">{actions}</div>}
      </div>
    </div>
  )
}

export function ErrorNotice({ error, onRetry }: { error: AppError; onRetry?: () => void }) {
  return (
    <Notice
      kind="error"
      title="Couldn't load this"
      actions={
        onRetry && (
          <button type="button" data-nav className={BTN_GLASS_SM} onClick={onRetry}>
            <RefreshCw className="h-4 w-4" aria-hidden="true" />
            Try again
          </button>
        )
      }
    >
      {error.message}
    </Notice>
  )
}

/** The empty state: a panel with a short headline, a line of help and an optional action. */
export function Empty({ title, children, action, icon }: { title: string; children?: ReactNode; action?: ReactNode; icon?: ReactNode }) {
  return (
    <div className="flex flex-col items-center rounded-xl px-6 py-10 text-center nimbus-glass">
      <div className="mb-3">{icon ?? <NimbusLogo size={32} decorative />}</div>
      <h2 className="text-lg font-medium text-pearl">{title}</h2>
      {children && <p className="mt-1.5 max-w-md text-sm text-muted">{children}</p>}
      {action && <div className="mt-5">{action}</div>}
    </div>
  )
}

/* ───────── artwork ───────── */

/** Dark, low-chroma cover tones: a page of missing artwork stays quiet, and neighbours still tell apart. */
const FALLBACK_TONES = ['#2b2723', '#23282b', '#2a2427', '#25291f', '#22262e', '#2d2622', '#1f2a29', '#29252d'] as const

function hash(s: string) {
  let h = 2166136261
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619)
  return h >>> 0
}

/** Plain cover for a title with no artwork (or art that fails to load): a tone picked from the title, and its name. */
export function ArtFallback({ seed, label }: { seed: string; label?: string }) {
  const tone = FALLBACK_TONES[hash(seed) % FALLBACK_TONES.length]!
  return (
    <div className="absolute inset-0 overflow-hidden" style={{ background: tone }} aria-hidden="true">
      {label && (
        <span className="absolute inset-x-3 top-1/2 -translate-y-1/2 text-center text-sm font-medium text-mist [text-wrap:balance]">
          {label}
        </span>
      )}
    </div>
  )
}

/**
 * Artwork that fills its (positioned) container, with the drawn fallback when there's no art or it fails. It fades in
 * once decoded, so a row fills in smoothly. `fallback` is text written over the drawn cover; leave it empty when the
 * title is already shown next to or over the picture.
 */
export function Art({
  src,
  alt,
  fallback,
  seed,
  className = '',
  position = 'object-center',
  fit = 'cover',
}: {
  src?: string | null
  alt: string
  fallback?: string
  /** What picks the fallback's palette; defaults to the alt or fallback text. */
  seed?: string
  className?: string
  /** object-position for the image, e.g. the design's object-[50%_22%] for backdrops. */
  position?: string
  /** contain: show the whole picture (a channel logo) instead of filling the box. */
  fit?: 'cover' | 'contain'
}) {
  // The address that failed, rather than a flag: a new address is not broken, with no reset pass after the render.
  const [brokenSrc, setBrokenSrc] = useState<string | null>(null)
  const broken = !!src && brokenSrc === src
  // Also by address: a new one starts faded out on its very first frame.
  const [loadedSrc, setLoadedSrc] = useState<string | null>(null)
  const loaded = !!src && (loadedSrc === src || loadedImages.has(src))
  const ref = useRef<HTMLImageElement>(null)
  useEffect(() => {
    // An image the browser already has can be complete before React attaches onLoad.
    if (src && ref.current?.complete && ref.current.naturalWidth > 0) setLoadedSrc(src)
  }, [src])
  if (!src || broken) return <ArtFallback seed={seed ?? (alt || fallback || '')} label={fallback ?? alt} />
  return (
    <img
      ref={ref}
      className={`absolute inset-0 h-full w-full ${fit === 'contain' ? 'object-contain p-[12%]' : 'object-cover'} ${position} transition-opacity duration-500 ${loaded ? 'opacity-100' : 'opacity-0'} ${className}`}
      src={artUrl(src)}
      alt={alt}
      loading="lazy"
      decoding="async"
      referrerPolicy="no-referrer"
      onLoad={() => {
        rememberLoaded(src)
        setLoadedSrc(src)
      }}
      onError={() => setBrokenSrc(src)}
    />
  )
}

/* ───────── loading placeholders ─────────
   Shaped like the content they stand in for, so nothing jumps when it arrives. Purely visual: the page announces
   loading to assistive tech once, through the visually hidden status text. */

const SKEL = 'rounded-xl bg-white/[0.05]'

function LoadingStatus() {
  return <span className="sr-only" role="status">Loading</span>
}

export function SkeletonRow({ count = 8, wide = false, title = true }: { count?: number; wide?: boolean; title?: boolean }) {
  return (
    <section aria-hidden="true">
      {title && <div className={`${SKEL} mb-3 h-6 w-48 rounded-lg`} />}
      <div className="flex gap-4 overflow-hidden">
        {Array.from({ length: count }, (_, i) => (
          <div key={i} className={`shrink-0 ${wide ? CARD_W.landscape : CARD_W.poster}`}>
            <div className={`${SKEL} ${CARD_ASPECT[wide ? 'landscape' : 'poster']}`} />
            {!wide && (
              <div className="mt-2 space-y-1.5 px-0.5">
                <div className={`${SKEL} h-3.5 w-4/5 rounded-md`} />
                <div className={`${SKEL} h-3 w-1/2 rounded-md`} />
              </div>
            )}
          </div>
        ))}
      </div>
    </section>
  )
}

export function SkeletonGrid({ count = 15 }: { count?: number }) {
  return (
    <div>
      <LoadingStatus />
      <div className={GRID.poster} aria-hidden="true">
        {Array.from({ length: count }, (_, i) => (
          <div key={i}>
            <div className={`${SKEL} aspect-[2/3]`} />
            <div className="mt-2 space-y-1.5 px-0.5">
              <div className={`${SKEL} h-3.5 w-4/5 rounded-md`} />
              <div className={`${SKEL} h-3 w-1/2 rounded-md`} />
            </div>
          </div>
        ))}
      </div>
    </div>
  )
}

export function HomeSkeleton() {
  return (
    <div className="space-y-10">
      <LoadingStatus />
      <div className="relative -mx-6 -mt-6 flex min-h-[380px] flex-col justify-end gap-3 overflow-hidden bg-white/[0.02] px-6 pb-8" aria-hidden="true">
        <div className={`${SKEL} h-4 w-40 rounded-md`} />
        <div className={`${SKEL} h-10 w-[min(420px,70%)] rounded-lg`} />
        <div className={`${SKEL} h-4 w-[min(560px,90%)] rounded-md`} />
        <div className={`${SKEL} h-4 w-[min(420px,70%)] rounded-md`} />
        <div className="mt-3 flex gap-3">
          <div className={`${SKEL} h-9 w-24 rounded-lg`} />
          <div className={`${SKEL} h-9 w-28 rounded-lg`} />
        </div>
      </div>
      <div className="space-y-8">
        <SkeletonRow count={4} wide />
        <SkeletonRow />
      </div>
    </div>
  )
}

/* ───────── media cards ───────── */

/** A card's shape follows the add-on's poster shape: tall posters, wide stills, or square channel logos. */
export type CardShape = 'poster' | 'landscape' | 'square'

const CARD_W: Record<CardShape, string> = {
  poster: 'w-[168px]',
  landscape: 'w-[256px]',
  square: 'w-[168px]',
}
const CARD_ASPECT: Record<CardShape, string> = { poster: 'aspect-[2/3]', landscape: 'aspect-video', square: 'aspect-square' }

/** Grid columns for a page of cards, by shape. */
export const GRID: Record<CardShape, string> = {
  poster: 'grid grid-cols-[repeat(auto-fill,minmax(156px,1fr))] gap-x-4 gap-y-5',
  square: 'grid grid-cols-[repeat(auto-fill,minmax(156px,1fr))] gap-x-4 gap-y-5',
  landscape: 'grid grid-cols-[repeat(auto-fill,minmax(240px,1fr))] gap-4',
}

/** An add-on that has no rating may send 0 or NaN for it; that isn't a rating to show. */
export const hasRating = (r: number | null | undefined): r is number => typeof r === 'number' && Number.isFinite(r) && r > 0

/** "2024 · ★ 7.8 · Drama": what an add-on gave us, nothing invented. Falls back to the type when it gave nothing. */
export function cardMeta(item: MediaSummary, withRating = false): string {
  const parts = [item.releaseInfo?.trim(), withRating && hasRating(item.rating) ? `★ ${item.rating.toFixed(1)}` : null, item.genres[0]]
  const shown = parts.filter((x): x is string => !!x)
  return shown.length > 0 ? shown.join(' · ') : typeLabel(item.mediaType)
}

export function shapeOf(shape: PosterShape | undefined): CardShape {
  return shape === 'landscape' ? 'landscape' : shape === 'square' ? 'square' : 'poster'
}

/**
 * The media card: portrait/square posters show a clean caption footer below the artwork (so titles never collide with
 * printed poster typography); wide landscape cards (Continue watching) keep the overlay scrim and progress bar on the
 * still. In a row it has a fixed width; in a grid (`fill`) it takes the cell.
 */
export function PosterCard({
  item,
  progress,
  onRemove,
  removeLabel = 'Remove from Continue watching',
  fill = false,
  shape,
  image,
  sub,
  href,
  label,
  withRating = false,
}: {
  item: MediaSummary
  progress?: { positionMs: number; durationMs: number }
  /** When set, a small X appears on hover/focus that calls this instead of opening the title. */
  onRemove?: () => void
  /** What the remove button says; Continue watching by default. */
  removeLabel?: string
  fill?: boolean
  shape?: CardShape
  /** Artwork to use instead of the poster (a wide still for Continue watching). Undefined while it is being chosen. */
  image?: string | null
  sub?: string | null
  href?: string
  label?: string
  withRating?: boolean
}) {
  const s = shape ?? shapeOf(item.posterShape)
  const meta = sub ?? cardMeta(item, withRating)
  const live = isLiveType(item.mediaType)
  const wide = s === 'landscape'
  const art = image === undefined ? item.poster : image
  const to = href ?? titleHref(item.mediaType, item.id, item.providerId)
  const ariaLabel = label ?? `${item.name}, ${meta}`
  return (
    <div className={`group relative shrink-0 ${fill ? 'w-full' : CARD_W[s]}`}>
      {wide ? (
        <Link
          to={to}
          title={item.name}
          aria-label={ariaLabel}
          data-nav
          className={`relative block ${CARD_ASPECT[s]} overflow-hidden rounded-xl border border-white/[0.08] bg-white/[0.04] text-left transition-colors duration-150 hover:border-white/30 nimbus-focus`}
        >
          <Art
            src={art}
            alt=""
            fallback=""
            seed={`${item.mediaType}/${item.id}`}
            position="object-[50%_22%]"
          />
          <div aria-hidden="true" className="absolute inset-0 bg-linear-to-t from-black/90 via-black/40 to-transparent" />
          <span
            aria-hidden="true"
            className="absolute left-3 top-3 inline-flex h-8 w-8 items-center justify-center rounded-full bg-pearl text-canvas opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100"
          >
            <Play className="ml-0.5 h-4 w-4 fill-canvas" />
          </span>
          <div className="absolute inset-x-0 bottom-0 p-3">
            {live && (
              <span className="mb-1 inline-flex items-center gap-1.5 text-xs font-medium text-live">
                <Radio className="h-4 w-4" aria-hidden="true" />
                {typeLabel(item.mediaType)}
              </span>
            )}
            <p className="truncate text-sm font-medium leading-snug text-pearl">{item.name}</p>
            <p className="mt-0.5 truncate text-xs tabular-nums text-mist">{meta}</p>
          </div>
          {progress && progress.durationMs > 0 && (
            <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-0.5 bg-white/20">
              <div className="h-full bg-accent" style={{ width: `${Math.max(4, pct(progress.positionMs, progress.durationMs))}%` }} />
            </div>
          )}
        </Link>
      ) : (
        <Link
          to={to}
          title={item.name}
          aria-label={ariaLabel}
          data-nav
          className="block rounded-xl text-left nimbus-focus"
        >
          <div className={`relative ${CARD_ASPECT[s]} overflow-hidden rounded-xl border border-white/[0.08] bg-white/[0.04] transition-colors duration-150 group-hover:border-white/30`}>
            <Art
              src={art}
              alt=""
              fallback=""
              seed={`${item.mediaType}/${item.id}`}
              position="object-center"
            />
            {progress && progress.durationMs > 0 && (
              <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-0.5 bg-white/20">
                <div className="h-full bg-accent" style={{ width: `${Math.max(4, pct(progress.positionMs, progress.durationMs))}%` }} />
              </div>
            )}
          </div>
          <div className="px-0.5 pt-2">
            {live && (
              <span className="mb-0.5 inline-flex items-center gap-1 text-[11px] font-medium text-live">
                <Radio className="h-3.5 w-3.5" aria-hidden="true" />
                {typeLabel(item.mediaType)}
              </span>
            )}
            <p className="line-clamp-2 text-[13px] font-medium leading-snug text-pearl transition-colors group-hover:text-white">
              {item.name}
            </p>
            <p className="mt-0.5 truncate text-xs tabular-nums text-muted">{meta}</p>
          </div>
        </Link>
      )}
      {onRemove && (
        <button
          type="button"
          onClick={onRemove}
          aria-label={`${removeLabel}: ${item.name}`}
          title={removeLabel}
          className="absolute right-2 top-2 z-10 flex h-7 w-7 cursor-pointer items-center justify-center rounded-full border border-white/15 bg-canvas/80 text-muted opacity-0 transition-opacity hover:text-pearl focus-visible:opacity-100 group-hover:opacity-100 nimbus-focus"
        >
          <X className="h-4 w-4" aria-hidden="true" />
        </button>
      )}
    </div>
  )
}

/** True when most items have wide artwork, so the row/grid should use wide cells. */
export function isWide(items: { posterShape?: string }[]): boolean {
  return items.length > 0 && items.filter((i) => i.posterShape === 'landscape').length * 2 >= items.length
}

/** The shape most of a list's items have, for laying out a row or grid of them. */
export function listShape(items: { posterShape?: PosterShape }[]): CardShape {
  if (isWide(items)) return 'landscape'
  return items.length > 0 && items.filter((i) => i.posterShape === 'square').length * 2 >= items.length ? 'square' : 'poster'
}

/**
 * The design's carousel: a heading with the scroll arrows on the right, over a row that scrolls sideways. `meta` sits
 * under the heading (the add-on it comes from) and `actions` beside the arrows ("See all").
 */
export function Carousel({ title, meta, actions, children }: { title: string; meta?: ReactNode; actions?: ReactNode; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null)
  const [edges, setEdges] = useState({ left: false, right: false })
  const update = () => {
    const el = ref.current
    if (!el) return
    const left = el.scrollLeft > 4
    const right = el.scrollLeft + el.clientWidth < el.scrollWidth - 4
    // Runs on every scroll event: only re-render when an arrow actually turns on or off.
    setEdges((e) => (e.left === left && e.right === right ? e : { left, right }))
  }
  // One pair of observers for the row's lifetime: the row's width changing, and items being added or removed.
  useEffect(() => {
    const el = ref.current
    if (!el) return
    update()
    const ro = new ResizeObserver(update)
    ro.observe(el)
    const mo = new MutationObserver(update)
    mo.observe(el, { childList: true })
    return () => {
      ro.disconnect()
      mo.disconnect()
    }
  }, [])
  const by = (dir: -1 | 1) => {
    const el = ref.current
    if (el) el.scrollBy({ left: dir * Math.max(360, Math.round(el.clientWidth * 0.72)), behavior: 'smooth' })
  }
  const scrolls = edges.left || edges.right
  return (
    <section aria-label={title} className="relative">
      <div className="mb-3 flex items-end justify-between gap-4">
        <div className="min-w-0">
          <h2 className={SECTION_TITLE}>{title}</h2>
          {meta && <div className="mt-0.5 flex flex-wrap items-center gap-2 text-xs text-muted">{meta}</div>}
        </div>
        <div className="flex flex-none items-center gap-2">
          {actions}
          {scrolls && (
            <>
              <button type="button" className={`${BTN_ICON} disabled:opacity-40`} disabled={!edges.left} onClick={() => by(-1)} aria-label={`Scroll ${title} left`}>
                <ChevronLeft className="h-4 w-4" aria-hidden="true" />
              </button>
              <button type="button" className={`${BTN_ICON} disabled:opacity-40`} disabled={!edges.right} onClick={() => by(1)} aria-label={`Scroll ${title} right`}>
                <ChevronRight className="h-4 w-4" aria-hidden="true" />
              </button>
            </>
          )}
        </div>
      </div>
      {/* Vertical padding leaves room for the cards' focus ring inside the scroller's clip. */}
      <div ref={ref} onScroll={update} className="-mx-1 -my-1 flex gap-4 overflow-x-auto p-1 no-scrollbar">
        {children}
      </div>
    </section>
  )
}

export function Rating({ value }: { value?: number | null }) {
  if (!hasRating(value)) return null
  return (
    <span className="inline-flex items-center gap-1 tabular-nums text-pearl">
      <Star className="h-4 w-4 fill-warn text-warn" aria-hidden="true" />
      {value.toFixed(1)}
    </span>
  )
}

export function MetaLine({ items }: { items: ReactNode[] }) {
  const shown = items.filter(Boolean)
  return (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted">
      {shown.map((x, i) => (
        <span key={i} className="contents">
          {i > 0 && <span aria-hidden="true" className="text-white/30">·</span>}
          {x}
        </span>
      ))}
    </div>
  )
}
