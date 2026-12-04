import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { AlertTriangle, ChevronLeft, ChevronRight, Info, Play, Radio, RefreshCw, Star, X } from 'lucide-react'
import type { AppError, MediaSummary, MediaType, PosterShape } from '../services/types'
import { pct, titleHref, typeLabel } from '../services/format'
import { NimbusLogo } from './NimbusLogo'
import { artUrl, loadedImages, rememberLoaded } from '../services/artwork'
import { BTN_GLASS_SM, BTN_ICON, SECTION_TITLE } from './glass'

/* ───────── status ───────── */

export function Spinner({ small }: { small?: boolean }) {
  return (
    <span
      role="status"
      aria-label="Loading"
      className={`inline-block animate-spin rounded-full border-2 border-white/15 border-t-celeste ${small ? 'h-4 w-4' : 'h-7 w-7'}`}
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
  info: { box: 'nimbus-glass', icon: 'text-celeste' },
  warn: { box: 'border border-warn/25 bg-warn/[0.08]', icon: 'text-warn' },
  error: { box: 'border border-danger/30 bg-danger/[0.08]', icon: 'text-danger' },
} as const

export function Notice({ kind = 'info', title, children, actions }: { kind?: 'info' | 'warn' | 'error'; title?: string; children?: ReactNode; actions?: ReactNode }) {
  const I = kind === 'info' ? Info : AlertTriangle
  const tone = NOTICE_TONE[kind]
  return (
    <div className={`flex gap-3 rounded-2xl p-4 text-sm text-mist ${tone.box}`} role={kind === 'error' ? 'alert' : undefined}>
      <I className={`mt-0.5 h-4 w-4 flex-none ${tone.icon}`} aria-hidden="true" />
      <div className="min-w-0 flex-1">
        {title && <strong className="mb-0.5 block font-semibold text-pearl">{title}</strong>}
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
          <button type="button" className={BTN_GLASS_SM} onClick={onRetry}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            Try again
          </button>
        )
      }
    >
      {error.message}
    </Notice>
  )
}

/** The design's empty state: a glass panel with a short headline, a line of help and an optional action. */
export function Empty({ title, children, action, icon }: { title: string; children?: ReactNode; action?: ReactNode; icon?: ReactNode }) {
  return (
    <div className="flex flex-col items-center rounded-[18px] p-10 text-center nimbus-glass">
      <div className="mb-3">{icon ?? <NimbusLogo size={48} decorative />}</div>
      <h2 className="font-display text-lg font-semibold text-pearl">{title}</h2>
      {children && <p className="mt-1.5 max-w-md text-sm text-muted">{children}</p>}
      {action && <div className="mt-5">{action}</div>}
    </div>
  )
}

/* ───────── artwork ───────── */

const FALLBACK_PALETTES = [
  { a: '#0E1726', b: '#1E140B', glow: '#F59E0B', shape: 'rings' },
  { a: '#0F172A', b: '#1E1B4B', glow: '#F97316', shape: 'waves' },
  { a: '#16140E', b: '#0B1A16', glow: '#D97706', shape: 'horizon' },
  { a: '#091524', b: '#161124', glow: '#38BDF8', shape: 'rings' },
  { a: '#0B101B', b: '#15192B', glow: '#6E8BFF', shape: 'monolith' },
  { a: '#091B17', b: '#1A180D', glow: '#10B981', shape: 'horizon' },
  { a: '#0D1326', b: '#191C30', glow: '#6E8BFF', shape: 'rings' },
  { a: '#1B0D16', b: '#0E1424', glow: '#F43F5E', shape: 'monolith' },
  { a: '#0B1120', b: '#1C142B', glow: '#6E8BFF', shape: 'waves' },
  { a: '#101324', b: '#1D1836', glow: '#818CF8', shape: 'monolith' },
  { a: '#091826', b: '#0F2536', glow: '#38BDF8', shape: 'rings' },
  { a: '#0A1A17', b: '#13212E', glow: '#34D399', shape: 'horizon' },
] as const

function hash(s: string) {
  let h = 2166136261
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619)
  return h >>> 0
}

/** Drawn cover for a title with no artwork (or art that fails to load): one of the design's palettes, picked from the title. */
export function ArtFallback({ seed, label }: { seed: string; label?: string }) {
  const p = FALLBACK_PALETTES[hash(seed) % FALLBACK_PALETTES.length]!
  const id = useId().replace(/[^a-zA-Z0-9_-]/g, '')
  return (
    <div className="absolute inset-0 overflow-hidden bg-canvas" aria-hidden="true">
      <svg viewBox="0 0 400 600" preserveAspectRatio="xMidYMid slice" className="h-full w-full">
        <defs>
          <linearGradient id={`bg-${id}`} x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor={p.a} />
            <stop offset="100%" stopColor={p.b} />
          </linearGradient>
          <radialGradient id={`glow-${id}`} cx="50%" cy="38%" r="55%">
            <stop offset="0%" stopColor={p.glow} stopOpacity="0.52" />
            <stop offset="55%" stopColor={p.glow} stopOpacity="0.14" />
            <stop offset="100%" stopColor="#090A0F" stopOpacity="0" />
          </radialGradient>
        </defs>
        <rect width="400" height="600" fill={`url(#bg-${id})`} />
        <rect width="400" height="600" fill={`url(#glow-${id})`} />
        {p.shape === 'rings' && (
          <g opacity="0.55" stroke={p.glow} fill="none">
            <circle cx="200" cy="220" r="115" strokeWidth="1.5" />
            <ellipse cx="200" cy="220" rx="185" ry="48" transform="rotate(-18 200 220)" strokeWidth="2" />
            <circle cx="200" cy="220" r="64" fill={p.glow} fillOpacity="0.14" strokeWidth="1" />
          </g>
        )}
        {p.shape === 'monolith' && (
          <g opacity="0.65">
            <rect x="148" y="95" width="104" height="270" rx="4" fill="#090A0F" stroke={p.glow} strokeOpacity="0.45" />
            <line x1="200" y1="60" x2="200" y2="410" stroke={p.glow} strokeOpacity="0.35" strokeWidth="1" />
            <circle cx="200" cy="180" r="24" fill={p.glow} fillOpacity="0.32" />
          </g>
        )}
        {p.shape === 'waves' && (
          <g opacity="0.5" fill="none" stroke={p.glow} strokeWidth="1.5">
            <path d="M-20 210 Q 100 140 200 210 T 420 210" />
            <path d="M-20 250 Q 100 180 200 250 T 420 250" strokeOpacity="0.7" />
            <path d="M-20 290 Q 100 220 200 290 T 420 290" strokeOpacity="0.4" />
            <circle cx="260" cy="145" r="36" fill={p.glow} fillOpacity="0.22" stroke="none" />
          </g>
        )}
        {p.shape === 'horizon' && (
          <g opacity="0.6">
            <circle cx="200" cy="215" r="78" fill={p.glow} fillOpacity="0.25" />
            <path d="M0 320 L115 245 L210 295 L305 225 L400 305 L400 600 L0 600 Z" fill="#090A0F" fillOpacity="0.82" />
            <path d="M0 355 L140 290 L265 340 L400 280 L400 600 L0 600 Z" fill="#090A0F" fillOpacity="0.92" />
          </g>
        )}
      </svg>
      {label && (
        <span className="absolute inset-x-3 top-1/2 -translate-y-1/2 text-center font-display text-sm font-semibold text-pearl/85 [text-wrap:balance]">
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
  const [loaded, setLoaded] = useState(() => !!src && loadedImages.has(src))
  const ref = useRef<HTMLImageElement>(null)
  useEffect(() => {
    // An image the browser already has can be complete before React attaches onLoad.
    setLoaded(!!src && (loadedImages.has(src) || !!(ref.current?.complete && ref.current.naturalWidth > 0)))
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
        setLoaded(true)
      }}
      onError={() => setBrokenSrc(src)}
    />
  )
}

/* ───────── loading placeholders ─────────
   Shaped like the content they stand in for, so nothing jumps when it arrives. Purely visual: the page announces
   loading to assistive tech once, through the visually hidden status text. */

const SKEL = 'animate-pulse rounded-[14px] bg-white/[0.05]'

function LoadingStatus() {
  return <span className="sr-only" role="status">Loading</span>
}

export function SkeletonRow({ count = 8, wide = false, title = true }: { count?: number; wide?: boolean; title?: boolean }) {
  return (
    <section aria-hidden="true">
      {title && <div className={`${SKEL} mb-4 h-6 w-48 rounded-lg`} />}
      <div className="flex gap-4 overflow-hidden sm:gap-5">
        {Array.from({ length: count }, (_, i) => (
          <div key={i} className={`${SKEL} shrink-0 ${wide ? CARD_W.landscape : CARD_W.poster} ${CARD_ASPECT[wide ? 'landscape' : 'poster']}`} />
        ))}
      </div>
    </section>
  )
}

export function SkeletonGrid({ count = 15 }: { count?: number }) {
  return (
    <div className={GRID.poster} aria-hidden="true">
      <LoadingStatus />
      {Array.from({ length: count }, (_, i) => (
        <div key={i} className={`${SKEL} aspect-[2/3]`} />
      ))}
    </div>
  )
}

export function HomeSkeleton() {
  return (
    <div className="space-y-10">
      <LoadingStatus />
      <div className="relative flex min-h-[470px] flex-col justify-end gap-4 overflow-hidden rounded-[22px] border border-white/[0.08] bg-white/[0.02] p-10 lg:min-h-[540px] lg:p-14" aria-hidden="true">
        <div className={`${SKEL} h-4 w-40 rounded-md`} />
        <div className={`${SKEL} h-14 w-[min(520px,80%)] rounded-xl`} />
        <div className={`${SKEL} h-4 w-[min(560px,90%)] rounded-md`} />
        <div className={`${SKEL} h-4 w-[min(420px,70%)] rounded-md`} />
        <div className="mt-3 flex gap-3">
          <div className={`${SKEL} h-11 w-36 rounded-xl`} />
          <div className={`${SKEL} h-11 w-44 rounded-xl`} />
        </div>
      </div>
      <SkeletonRow count={4} wide />
      <SkeletonRow />
    </div>
  )
}

/* ───────── media cards ───────── */

/** A card's shape follows the add-on's poster shape: tall posters, wide stills, or square channel logos. */
export type CardShape = 'poster' | 'landscape' | 'square'

const CARD_W: Record<CardShape, string> = {
  poster: 'w-[186px] sm:w-[216px] lg:w-[238px]',
  landscape: 'w-[290px] sm:w-[332px] lg:w-[366px]',
  square: 'w-[186px] sm:w-[216px] lg:w-[238px]',
}
const CARD_ASPECT: Record<CardShape, string> = { poster: 'aspect-[2/3]', landscape: 'aspect-video', square: 'aspect-square' }

/** Grid columns for a page of cards, by shape. */
export const GRID: Record<CardShape, string> = {
  poster: 'grid grid-cols-2 gap-5 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-6',
  square: 'grid grid-cols-2 gap-5 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-6',
  landscape: 'grid grid-cols-1 gap-5 sm:grid-cols-2 lg:grid-cols-3 2xl:grid-cols-4',
}

const isLiveType = (t: MediaType) => t === 'tv' || t === 'channel'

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
 * The design's media card: artwork with an obsidian scrim and the title over it. In a row it has a fixed width; in a
 * grid (`fill`) it takes the cell. Opens the title; `href` overrides that (Continue Watching resumes playback).
 */
export function PosterCard({
  item,
  progress,
  onRemove,
  removeLabel = 'Remove from Continue Watching',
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
  /** What the remove button says; Continue Watching by default. */
  removeLabel?: string
  fill?: boolean
  shape?: CardShape
  /** Artwork to use instead of the poster (a wide still for Continue Watching). Undefined while it is being chosen. */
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
  return (
    <div className={`group relative shrink-0 ${fill ? 'w-full' : CARD_W[s]}`}>
      <Link
        to={href ?? titleHref(item.mediaType, item.id, item.providerId)}
        title={item.name}
        aria-label={label ?? `${item.name}, ${meta}`}
        data-nav
        className={`relative block ${CARD_ASPECT[s]} overflow-hidden rounded-[14px] border border-white/[0.08] bg-white/[0.04] text-left nimbus-focus transition-[transform,border-color] duration-200 hover:-translate-y-1 hover:border-celeste/60 focus-visible:-translate-y-1`}
      >
        <Art
          src={art}
          alt=""
          fallback=""
          seed={`${item.mediaType}/${item.id}`}
          position={wide ? 'object-[50%_22%]' : 'object-center'}
          className="transition-transform duration-300 group-hover:scale-[1.04]"
        />
        <div aria-hidden="true" className="absolute inset-0 bg-gradient-to-t from-canvas/95 via-canvas/35 to-transparent" />
        {wide && (
          <span
            aria-hidden="true"
            className="absolute left-3.5 top-3.5 inline-flex h-9 w-9 items-center justify-center rounded-full bg-pearl/90 text-canvas opacity-0 shadow-lg transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100"
          >
            <Play className="ml-0.5 h-4 w-4 fill-canvas" />
          </span>
        )}
        <div className="absolute inset-x-0 bottom-0 p-4">
          {live && (
            <span className="mb-1 inline-flex items-center gap-1.5 text-xs font-medium text-[#FF4D4D]">
              <Radio className="h-3.5 w-3.5" aria-hidden="true" />
              {typeLabel(item.mediaType)}
            </span>
          )}
          <p className={`font-display font-bold leading-snug tracking-tight text-pearl ${wide ? 'truncate text-base' : 'line-clamp-2 text-base sm:text-lg'}`}>
            {item.name}
          </p>
          <p className="mt-1 truncate text-xs tabular-nums text-muted">{meta}</p>
        </div>
        {progress && progress.durationMs > 0 && (
          <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-1 bg-white/15">
            <div className="h-full bg-celeste" style={{ width: `${Math.max(4, pct(progress.positionMs, progress.durationMs))}%` }} />
          </div>
        )}
      </Link>
      {onRemove && (
        <button
          type="button"
          onClick={onRemove}
          aria-label={`${removeLabel}: ${item.name}`}
          title={removeLabel}
          className="absolute right-3 top-3 z-10 flex h-7 w-7 cursor-pointer items-center justify-center rounded-full border border-white/15 bg-canvas/80 text-muted opacity-0 transition-opacity hover:text-pearl focus-visible:opacity-100 group-hover:opacity-100 nimbus-focus"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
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
      <div className="mb-4 flex items-end justify-between gap-4">
        <div className="min-w-0">
          <h2 className={SECTION_TITLE}>{title}</h2>
          {meta && <div className="mt-0.5 flex flex-wrap items-center gap-2 text-xs text-faint">{meta}</div>}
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
      {/* Vertical padding leaves room for the cards' hover lift and focus ring inside the scroller's clip. */}
      <div ref={ref} onScroll={update} className="-my-2 flex gap-4 overflow-x-auto py-2 no-scrollbar sm:gap-5">
        {children}
      </div>
    </section>
  )
}

export function Rating({ value }: { value?: number | null }) {
  if (!hasRating(value)) return null
  return (
    <span className="inline-flex items-center gap-1 tabular-nums text-pearl">
      <Star className="h-3.5 w-3.5 fill-warn text-warn" aria-hidden="true" />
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
