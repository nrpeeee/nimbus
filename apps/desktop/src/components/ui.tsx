import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import type { AppError, MediaSummary } from '../services/types'
import { pct, titleHref, typeLabel } from '../services/format'
import * as Icon from './Icons'
import { NimbusLogo } from './NimbusLogo'
import { loadedImages } from '../services/artwork'

export function Spinner({ small }: { small?: boolean }) {
  return <div className={small ? 'spinner sm' : 'spinner'} role="status" aria-label="Loading" />
}

export function Loading() {
  return (
    <div className="center">
      <Spinner />
    </div>
  )
}

export function Notice({ kind = 'info', title, children, actions }: { kind?: 'info' | 'warn' | 'error'; title?: string; children?: ReactNode; actions?: ReactNode }) {
  const I = kind === 'info' ? Icon.Info : Icon.Alert
  return (
    <div className={`notice ${kind}`} role={kind === 'error' ? 'alert' : undefined}>
      <I />
      <div className="grow">
        {title && <strong>{title}</strong>}
        {children}
        {actions && <div className="actions">{actions}</div>}
      </div>
    </div>
  )
}

export function ErrorNotice({ error, onRetry }: { error: AppError; onRetry?: () => void }) {
  return (
    <Notice kind="error" title="Couldn't load this" actions={onRetry && <button className="btn sm" onClick={onRetry}><Icon.Refresh />Try again</button>}>
      {error.message}
    </Notice>
  )
}

export function Empty({ title, children, action }: { title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty">
      <NimbusLogo size={72} className="art" />
      <h2>{title}</h2>
      {children && <p>{children}</p>}
      {action}
    </div>
  )
}

/** Poster image with a gradient fallback when there's no art or it fails. It fades in once decoded, so a row fills in smoothly. */
export function Art({ src, alt, fallback }: { src?: string | null; alt: string; fallback?: string }) {
  const [broken, setBroken] = useState(false)
  const [loaded, setLoaded] = useState(() => !!src && loadedImages.has(src))
  const ref = useRef<HTMLImageElement>(null)
  useEffect(() => {
    setBroken(false)
    // An image the browser already has can be complete before React attaches onLoad.
    setLoaded(!!src && (loadedImages.has(src) || !!(ref.current?.complete && ref.current.naturalWidth > 0)))
  }, [src])
  // With alt="" the picture is decorative (the title is already written next to it), so its stand-in text is too.
  if (!src || broken) return <div className="poster-fallback" aria-hidden={alt === '' ? true : undefined}>{fallback ?? alt}</div>
  return (
    <img
      ref={ref}
      className={`art-img${loaded ? ' loaded' : ''}`}
      src={src}
      alt={alt}
      loading="lazy"
      decoding="async"
      referrerPolicy="no-referrer"
      onLoad={() => {
        loadedImages.add(src)
        setLoaded(true)
      }}
      onError={() => setBroken(true)}
    />
  )
}

/* ───────── loading placeholders ─────────
   Shaped like the content they stand in for, so nothing jumps when it arrives. Purely visual: the page announces
   loading to assistive tech once, through the visually hidden status text. */

function LoadingStatus() {
  return <span className="sr-only" role="status">Loading</span>
}

export function SkeletonRow({ count = 8, wide = false, title = true }: { count?: number; wide?: boolean; title?: boolean }) {
  return (
    <section className="section skel-row" aria-hidden="true">
      {title && <div className="skel skel-title" />}
      <div className={`skel-cards${wide ? ' wide' : ''}`}>
        {Array.from({ length: count }, (_, i) => (
          <div key={i} className="skel-card">
            <div className="skel skel-art" />
            {!wide && <div className="skel skel-line" />}
            {!wide && <div className="skel skel-line short" />}
          </div>
        ))}
      </div>
    </section>
  )
}

export function SkeletonGrid({ count = 18 }: { count?: number }) {
  return (
    <div className="grid" aria-hidden="true">
      <LoadingStatus />
      {Array.from({ length: count }, (_, i) => (
        <div key={i} className="skel-card">
          <div className="skel skel-art" />
          <div className="skel skel-line" />
          <div className="skel skel-line short" />
        </div>
      ))}
    </div>
  )
}

export function HomeSkeleton() {
  return (
    <>
      <LoadingStatus />
      <div className="skel-hero" aria-hidden="true">
        <div className="skel skel-kicker" />
        <div className="skel skel-h1" />
        <div className="skel skel-h1 short" />
        <div className="skel-pills"><div className="skel skel-pill" /><div className="skel skel-pill" /><div className="skel skel-pill" /></div>
        <div className="skel skel-text" />
        <div className="skel skel-text short" />
        <div className="skel-pills"><div className="skel skel-cta" /><div className="skel skel-cta ghost" /></div>
      </div>
      <SkeletonRow count={4} wide />
      <SkeletonRow />
    </>
  )
}

export function DetailsSkeleton() {
  return (
    <div className="details" aria-hidden="true">
      <LoadingStatus />
      <div className="details-body">
        <div className="skel details-poster" />
        <div className="details-info">
          <div className="skel skel-line short" />
          <div className="skel skel-h1" />
          <div className="skel-pills"><div className="skel skel-pill" /><div className="skel skel-pill" /></div>
          <div className="skel skel-text" />
          <div className="skel skel-text" />
          <div className="skel skel-text short" />
          <div className="skel-pills"><div className="skel skel-cta" /><div className="skel skel-cta ghost" /></div>
        </div>
      </div>
    </div>
  )
}

export function PosterCard({ item, progress }: { item: MediaSummary; progress?: { positionMs: number; durationMs: number } }) {
  return (
    <Link className={`poster ${item.posterShape ?? 'poster'}`} to={titleHref(item.mediaType, item.id, item.providerId)} title={item.name}>
      <div className="poster-art">
        <Art src={item.poster} alt="" fallback={item.name} />
        {progress && progress.durationMs > 0 && (
          <div className="progress-track"><div className="progress-fill" style={{ width: `${pct(progress.positionMs, progress.durationMs)}%` }} /></div>
        )}
      </div>
      <div className="poster-meta">
        <div className="poster-title">{item.name}</div>
        <div className="poster-sub">
          {item.releaseInfo && <span>{item.releaseInfo}</span>}
          {item.rating != null && <span><span className="star">★</span> {item.rating.toFixed(1)}</span>}
          {!item.releaseInfo && item.rating == null && <span>{typeLabel(item.mediaType)}</span>}
        </div>
      </div>
    </Link>
  )
}

/** A horizontally scrolling row with arrow buttons. */
/** True when most items have wide artwork, so the row/grid should use wide cells. */
export function isWide(items: { posterShape?: string }[]): boolean {
  return items.length > 0 && items.filter((i) => i.posterShape === 'landscape').length * 2 >= items.length
}

export function Row({ children, className = '' }: { children: ReactNode; className?: string }) {
  const ref = useRef<HTMLDivElement>(null)
  const [edges, setEdges] = useState({ left: false, right: false })
  const update = () => {
    const el = ref.current
    if (!el) return
    const left = el.scrollLeft > 4
    const right = el.scrollLeft + el.clientWidth < el.scrollWidth - 4
    // Runs on every scroll event: only re-render when an arrow actually appears or disappears.
    setEdges((e) => (e.left === left && e.right === right ? e : { left, right }))
  }
  // One observer for the row's lifetime (it also fires when the row's width changes); new items only need a re-check.
  useEffect(() => {
    const el = ref.current
    if (!el) return
    const ro = new ResizeObserver(update)
    ro.observe(el)
    return () => ro.disconnect()
  }, [])
  useEffect(update, [children])
  const by = (dir: number) => ref.current?.scrollBy({ left: dir * (ref.current.clientWidth * 0.85), behavior: 'smooth' })
  return (
    <div className="row">
      <button className="row-arrow left" hidden={!edges.left} onClick={() => by(-1)} aria-label="Scroll left"><Icon.ChevronLeft /></button>
      <div ref={ref} className={`row-scroll ${className}`} onScroll={update}>{children}</div>
      <button className="row-arrow right" hidden={!edges.right} onClick={() => by(1)} aria-label="Scroll right"><Icon.ChevronRight /></button>
    </div>
  )
}

export function Rating({ value }: { value?: number | null }) {
  if (value == null) return null
  return <span className="rating"><Icon.Star />{value.toFixed(1)}</span>
}

export function MetaLine({ items }: { items: ReactNode[] }) {
  const shown = items.filter(Boolean)
  return (
    <div className="meta-line">
      {shown.map((x, i) => (
        <span key={i} style={{ display: 'contents' }}>
          {i > 0 && <span className="sep" />}
          {x}
        </span>
      ))}
    </div>
  )
}
