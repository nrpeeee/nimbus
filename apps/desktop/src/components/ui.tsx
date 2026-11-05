import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import type { AppError, MediaSummary } from '../services/types'
import { pct, titleHref, typeLabel } from '../services/format'
import * as Icon from './Icons'

/** The Nimbus mark: a cloud with a play cut-out, in the brand gradient. */
export function BrandMark({ className = 'brand-mark' }: { className?: string }) {
  return (
    <svg className={className} viewBox="0 0 32 32" aria-hidden="true">
      <defs>
        <linearGradient id="nimbus-g" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#53D9FF" />
          <stop offset="1" stopColor="#B57BFF" />
        </linearGradient>
      </defs>
      <path fill="url(#nimbus-g)" d="M9.2 26.5h14.1a6.7 6.7 0 0 0 1.6-13.2 9 9 0 0 0-17.3 1.6A5.9 5.9 0 0 0 9.2 26.5Z" />
      <path className="cut" d="M14 15.3v7.4c0 .6.7 1 1.2.7l6-3.7c.5-.3.5-1 0-1.3l-6-3.7c-.5-.3-1.2 0-1.2.6Z" />
    </svg>
  )
}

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
      <BrandMark className="art" />
      <h3>{title}</h3>
      {children && <p>{children}</p>}
      {action}
    </div>
  )
}

/** Poster image with a gradient fallback when there's no art or it fails. */
export function Art({ src, alt, fallback }: { src?: string | null; alt: string; fallback?: string }) {
  const [broken, setBroken] = useState(false)
  useEffect(() => setBroken(false), [src])
  if (!src || broken) return <div className="poster-fallback">{fallback ?? alt}</div>
  return <img src={src} alt={alt} loading="lazy" decoding="async" referrerPolicy="no-referrer" onError={() => setBroken(true)} />
}

export function PosterCard({ item, progress }: { item: MediaSummary; progress?: { positionMs: number; durationMs: number } }) {
  return (
    <Link className={`poster ${item.posterShape ?? 'poster'}`} to={titleHref(item.mediaType, item.id, item.providerId)} title={item.name}>
      <div className="poster-art">
        <Art src={item.poster} alt={item.name} />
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
    setEdges({ left: el.scrollLeft > 4, right: el.scrollLeft + el.clientWidth < el.scrollWidth - 4 })
  }
  useEffect(() => {
    update()
    const el = ref.current
    if (!el) return
    const ro = new ResizeObserver(update)
    ro.observe(el)
    return () => ro.disconnect()
  }, [children])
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
