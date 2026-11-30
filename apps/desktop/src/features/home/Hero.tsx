import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { titleHref, typeLabel } from '../../services/format'
import type { MediaSummary } from '../../services/types'
import { detailsKey, getDetails, useDetails } from '../../services/detailsCache'
import { artUrl, preloadArtwork, useArtwork } from '../../services/artwork'
import { useAmbient } from '../../services/ambient'
import { Rating } from '../../components/ui'
import { RateButton, useSaved } from '../../components/TitleActions'
import * as Icon from '../../components/Icons'

/** How long each featured title stays before the next one. */
const ROTATE_MS = 9000

/** Featured titles already shown this session: the hero's entrance plays once, not on every return to Home. */
const heroSeen = new Set<string>()

function usePrefersReducedMotion() {
  const [reduced, setReduced] = useState(() => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false)
  useEffect(() => {
    const mq = window.matchMedia?.('(prefers-reduced-motion: reduce)')
    if (!mq) return
    const h = () => setReduced(mq.matches)
    mq.addEventListener('change', h)
    return () => mq.removeEventListener('change', h)
  }, [])
  return reduced
}

/**
 * The Home hero: rotates through a few featured titles, crossfading their backdrops and tinting the page with each
 * one's color. Rotation pauses while the pointer or keyboard focus is on it, while it is mostly scrolled out of view,
 * while the window is hidden, and by default when the system asks for reduced motion; the pause button and the dots
 * give manual control.
 */
export function Hero({ items, onSkip }: { items: MediaSummary[]; onSkip?: (item: MediaSummary) => void }) {
  const count = items.length
  const [index, setIndex] = useState(0)
  const at = count > 0 ? index % count : 0
  // Home renders the hero only when there are featured titles, so there is always one at `at`.
  const item = items[at] as MediaSummary
  const key = detailsKey(item)

  const [enter] = useState(() => !heroSeen.has(key))
  // The text fades across only when the title changes, not when Home is opened again.
  const firstKey = useRef(key)
  useEffect(() => {
    heroSeen.add(key)
  }, [key])

  // ── what to show: wait for the details before choosing the image, so the poster never flashes before the backdrop
  const details = useDetails(item)
  const saved = useSaved(item, details.data?.favorite)
  const d = details.data?.details
  const bg = details.settled ? (d?.background ?? item.poster ?? null) : null
  const art = useArtwork(bg, true)

  // Backdrops stack: the newest fades in over the previous one, which stays until it is fully covered.
  const [layers, setLayers] = useState<string[]>([])
  // The entrance animation belongs to the first backdrop only; once a second one has come, no layer is "first" again.
  const firstBg = useRef<string | null>(null)
  const moved = useRef(false)
  useEffect(() => {
    if (!art.ready || !bg) return
    if (firstBg.current === null) firstBg.current = bg
    else if (bg !== firstBg.current) moved.current = true
    setLayers((l) => (l[l.length - 1] === bg ? l : [...l.filter((x) => x !== bg), bg].slice(-2)))
    // Once the newest has faded in (1.1 s) the one under it is hidden for good: let go of it and its decoded image.
    const t = window.setTimeout(() => setLayers((l) => (l.length > 1 ? [bg] : l)), 1300)
    return () => window.clearTimeout(t)
  }, [art.ready, bg])

  // Keep the last color while the next image loads, rather than flashing back to the plain canvas.
  const [tint, setTint] = useState<string | null>(null)
  useEffect(() => {
    if (art.ready) setTint(art.tint)
  }, [art.ready, art.tint])
  useAmbient(tint)

  // Fetch the next title's details and backdrop ahead of time, so the switch is instant.
  const next = count > 1 ? items[(at + 1) % count] : null
  useEffect(() => {
    if (!next) return
    getDetails(next)
      .then((v) => preloadArtwork(v.details.background ?? next.poster))
      .catch(() => {})
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [next && detailsKey(next)])

  // ── rotation
  const reduced = usePrefersReducedMotion()
  const [userPaused, setUserPaused] = useState(reduced)
  useEffect(() => setUserPaused(reduced), [reduced])
  const [engaged, setEngaged] = useState(false) // pointer over it or focus inside it
  const [inView, setInView] = useState(true)
  const [pageVisible, setPageVisible] = useState(() => document.visibilityState !== 'hidden')
  const section = useRef<HTMLElement>(null)
  useEffect(() => {
    const el = section.current
    if (!el || !('IntersectionObserver' in window)) return
    const io = new IntersectionObserver(([e]) => setInView((e?.intersectionRatio ?? 0) >= 0.5), { threshold: [0, 0.5, 1] })
    io.observe(el)
    return () => io.disconnect()
  }, [])
  useEffect(() => {
    const h = () => setPageVisible(document.visibilityState !== 'hidden')
    document.addEventListener('visibilitychange', h)
    return () => document.removeEventListener('visibilitychange', h)
  }, [])
  // A dialog, the sources drawer or the command palette is open over the page: nobody is looking at the hero.
  const [overlayOpen, setOverlayOpen] = useState(false)
  useEffect(() => {
    const check = () => setOverlayOpen(!!document.querySelector('.palette-scrim, .modal-scrim, .pop'))
    document.addEventListener('focusin', check)
    document.addEventListener('focusout', check)
    return () => {
      document.removeEventListener('focusin', check)
      document.removeEventListener('focusout', check)
    }
  }, [])
  const running = count > 1 && !userPaused && !engaged && inView && pageVisible && !overlayOpen

  // A pause keeps the time already spent on the current title, so the dot's progress and the switch stay in step.
  const remaining = useRef(ROTATE_MS)
  useEffect(() => {
    remaining.current = ROTATE_MS
  }, [at])
  useEffect(() => {
    if (!running) return
    const started = performance.now()
    const t = window.setTimeout(() => setIndex((i) => (i + 1) % count), remaining.current)
    return () => {
      window.clearTimeout(t)
      remaining.current = Math.max(0, remaining.current - (performance.now() - started))
    }
  }, [running, at, count])

  if (!item) return null
  const description = d?.description ?? item.description
  const href = titleHref(item.mediaType, item.id, item.providerId)
  const resume = details.data?.resume
  const playHref = `${href}${item.providerId ? '&' : '?'}play=1`

  return (
    <section
      ref={section}
      className={`hero${enter ? ' enter' : ''}`}
      aria-roledescription="carousel"
      aria-label="Featured"
      onMouseEnter={() => setEngaged(true)}
      onMouseLeave={() => setEngaged(false)}
      onFocus={() => setEngaged(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setEngaged(false)
      }}
    >
      {layers.map((src, i) => (
        <div
          key={src}
          className={`hero-bg${i === 0 && layers.length === 1 && !moved.current ? ' first' : ' fade'}`}
          style={{ backgroundImage: `url("${artUrl(src).replace(/["\\]/g, encodeURIComponent)}")` }}
        />
      ))}
      <div
        key={key}
        className={`hero-body${key !== firstKey.current ? ' swap' : ''}`}
        role="group"
        aria-roledescription="slide"
        aria-label={count > 1 ? `${at + 1} of ${count}: ${item.name}` : item.name}
      >
        <TitleMeta type={item.mediaType} year={item.releaseInfo} runtime={d?.runtime} rating={item.rating} />
        <h1>{item.name}</h1>
        {description && <p className="synopsis">{description}</p>}
      </div>
      <div className="hero-bar">
        <div className="hero-actions">
          <Link className="btn cta" to={playHref}>
            <Icon.Play className="play-glyph" /> {resume ? 'Resume' : 'Play'}
          </Link>
          <Link className="btn glass" to={href}>
            <Icon.Info /> More info
          </Link>
          <span className="sep" aria-hidden="true" />
          <button
            className={`icon-btn round glass${saved.saved ? ' on' : ''}`}
            onClick={saved.toggle}
            disabled={saved.busy}
            aria-pressed={saved.saved}
            aria-label={saved.saved ? `Remove ${item.name} from your library` : `Add ${item.name} to your library`}
            title={saved.saved ? 'In your library' : 'Add to library'}
          >
            {saved.saved ? <Icon.Check /> : <Icon.Plus />}
          </button>
          <RateButton item={item} />
          {onSkip && (
            <button className="icon-btn round glass" onClick={() => onSkip(item)} aria-label={`Skip ${item.name} and hide it from Featured for a week`} title="Skip featured">
              <Icon.SkipFwd />
            </button>
          )}
        </div>
        {count > 1 && (
          <div className="hero-side">
            <div className="hero-dots glass" role="group" aria-label="Featured titles">
              {items.map((it, i) => (
                <button
                  key={detailsKey(it)}
                  className={i === at ? 'on' : undefined}
                  aria-label={`${i + 1} of ${count}: ${it.name}`}
                  aria-current={i === at ? 'true' : undefined}
                  onClick={() => setIndex(i)}
                >
                  <span className="dot" aria-hidden="true">
                    {i === at && <span key={at} className="fill" style={{ animationDuration: `${ROTATE_MS}ms`, animationPlayState: running ? 'running' : 'paused' }} />}
                  </span>
                </button>
              ))}
              <button
                className="hero-pause"
                aria-label={userPaused ? 'Resume rotating featured titles' : 'Pause rotating featured titles'}
                aria-pressed={userPaused}
                onClick={() => setUserPaused((p) => !p)}
              >
                {userPaused ? <Icon.Play /> : <Icon.Pause />}
              </button>
            </div>
          </div>
        )}
      </div>
    </section>
  )
}

/** `Movie • 2017 • 164 min • ★ 8.0`: the compact line above a title on the hero and the title page. */
export function TitleMeta({ type, year, runtime, rating, extra }: { type: string; year?: string | null; runtime?: string | null; rating?: number | null; extra?: ReactNode }) {
  const parts = [typeLabel(type as MediaSummary['mediaType']), year, runtime].filter((x): x is string => typeof x === 'string' && x.trim() !== '')
  return (
    <div className="title-meta">
      {parts.map((p) => <span key={p}>{p}</span>)}
      {typeof rating === 'number' && Number.isFinite(rating) && rating > 0 && <span><Rating value={rating} /></span>}
      {extra && <span>{extra}</span>}
    </div>
  )
}
