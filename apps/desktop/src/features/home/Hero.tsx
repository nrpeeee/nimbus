import { useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { Bookmark, Check, Info, Pause, Play, Radio } from 'lucide-react'
import { titleHref, typeLabel } from '../../services/format'
import type { MediaSummary } from '../../services/types'
import { detailsKey, getDetails, useDetails } from '../../services/detailsCache'
import { artUrl, preloadArtwork, useArtwork } from '../../services/artwork'
import { useAmbient } from '../../services/ambient'
import { hasRating } from '../../components/ui'
import { BTN_GLASS, BTN_PRIMARY } from '../../components/glass'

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

/** Whether a dialog, drawer or the command palette is open over the page (nobody is looking at the hero then). */
function useOverlayOpen() {
  const [open, setOpen] = useState(false)
  useEffect(() => {
    const check = () => setOpen(!!document.querySelector('[data-overlay]'))
    document.addEventListener('focusin', check)
    document.addEventListener('focusout', check)
    return () => {
      document.removeEventListener('focusin', check)
      document.removeEventListener('focusout', check)
    }
  }, [])
  return open
}

/**
 * The design's hero marquee: a rounded full-width showcase that rotates through a few featured titles, crossfading
 * their backdrops and tinting the page with each one's color. Rotation pauses while the pointer or keyboard focus is
 * on it, while it is mostly scrolled out of view, while the window is hidden, while a dialog is open, and by default
 * when the system asks for reduced motion; the pause button and the selector give manual control.
 */
export function Hero({
  items,
  favorites,
  onToggleFavorite,
}: {
  items: MediaSummary[]
  /** `mediaType/id` of every title in the library, for the bookmark button. */
  favorites: Set<string>
  onToggleFavorite: (item: MediaSummary, favorite: boolean) => void
}) {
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
  const overlayOpen = useOverlayOpen()
  const running = count > 1 && !userPaused && !engaged && inView && pageVisible && !overlayOpen

  // A pause keeps the time already spent on the current title, so the selector's progress and the switch stay in step.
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
  const live = item.mediaType === 'tv' || item.mediaType === 'channel'
  // Only what the add-on gave: year, rating, runtime and up to two genres.
  const meta = [
    item.releaseInfo?.trim(),
    hasRating(item.rating) ? `★ ${item.rating.toFixed(1)}` : null,
    d?.runtime?.trim(),
    item.genres.slice(0, 2).join(' / '),
  ].filter((x): x is string => !!x)
  const description = d?.description ?? item.description
  const href = titleHref(item.mediaType, item.id, item.providerId)
  const resume = details.data?.resume
  const saved = favorites.has(`${item.mediaType}/${item.id}`)

  return (
    <section
      ref={section}
      aria-roledescription="carousel"
      aria-label="Featured"
      className="relative isolate w-full overflow-hidden rounded-[22px] border border-white/[0.08] bg-canvas"
      onMouseEnter={() => setEngaged(true)}
      onMouseLeave={() => setEngaged(false)}
      onFocus={() => setEngaged(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setEngaged(false)
      }}
    >
      {/* Full-bleed backdrop, crossfading between titles */}
      <div className="absolute inset-0 -z-10" aria-hidden="true">
        {layers.map((src, i) => {
          const first = i === 0 && layers.length === 1 && !moved.current
          return (
            <div
              key={src}
              className={`absolute inset-0 scale-[1.03] bg-cover bg-[50%_22%] ${
                first ? (enter ? 'animate-[nimbus-zoom-in_1.2s_cubic-bezier(.2,.7,.2,1)_both]' : '') : 'animate-[nimbus-fade_1.1s_ease_both]'
              }`}
              style={{ backgroundImage: `url("${artUrl(src).replace(/["\\]/g, encodeURIComponent)}")` }}
            />
          )
        })}
        {/* The design's obsidian masks, in the page's ambient tint so the wash has no seams */}
        <div className="absolute inset-0 bg-gradient-to-r from-[var(--bg-tint)] via-[color-mix(in_srgb,var(--bg-tint)_75%,transparent)] to-transparent" />
        <div className="absolute inset-0 bg-gradient-to-t from-[var(--bg-tint)] via-[color-mix(in_srgb,var(--bg-tint)_30%,transparent)] to-transparent" />
      </div>

      <div
        key={key}
        role="group"
        aria-roledescription="slide"
        aria-label={count > 1 ? `${at + 1} of ${count}: ${item.name}` : item.name}
        className={`relative flex min-h-[470px] max-w-2xl flex-col justify-end px-6 pb-16 pt-24 sm:px-10 lg:min-h-[540px] lg:px-14 ${
          key !== firstKey.current
            ? 'animate-[nimbus-rise_.7s_cubic-bezier(.2,.7,.2,1)_both]'
            : enter
              ? 'animate-[nimbus-rise_.6s_cubic-bezier(.2,.7,.2,1)_.1s_both]'
              : ''
        }`}
      >
        <div className="mb-3 flex flex-wrap items-center gap-3 text-sm font-medium">
          {live ? (
            <span className="inline-flex items-center gap-2 text-[#FF4D4D]">
              <Radio className="h-4 w-4" aria-hidden="true" />
              {typeLabel(item.mediaType)}
            </span>
          ) : (
            <span className="text-[#F59E0B]">Featured</span>
          )}
          {meta.length > 0 && (
            <>
              <span aria-hidden="true" className="text-white/30">·</span>
              <span className="tabular-nums text-muted">{meta.join(' · ')}</span>
            </>
          )}
        </div>

        {/* Set type, not the logo artwork: logos are composed centered, which reads as a ragged indent in this left-aligned layout. */}
        <h1 className="mb-4 font-display text-4xl font-extrabold leading-[1.03] tracking-tight text-pearl [text-wrap:balance] sm:text-5xl lg:text-6xl">
          {item.name}
        </h1>

        {description && <p className="mb-7 line-clamp-2 max-w-xl text-sm leading-relaxed text-mist sm:text-base">{description}</p>}

        <div className="flex flex-wrap items-center gap-3">
          <Link className={`${BTN_PRIMARY} shrink-0`} to={`${href}${item.providerId ? '&' : '?'}play=1`} data-nav>
            <Play className="h-4 w-4 fill-canvas" aria-hidden="true" />
            {resume?.label ?? 'Play Now'}
          </Link>
          <Link className={`${BTN_GLASS} shrink-0`} to={href} data-nav>
            <Info className="h-4 w-4 text-muted" aria-hidden="true" />
            Details & Streams
          </Link>
          <button
            type="button"
            onClick={() => onToggleFavorite(item, !saved)}
            aria-label={saved ? `Remove ${item.name} from Library` : `Add ${item.name} to Library`}
            aria-pressed={saved}
            data-nav
            className="inline-flex h-11 w-11 shrink-0 cursor-pointer items-center justify-center rounded-xl text-pearl transition-colors duration-150 nimbus-glass hover:bg-white/[0.08] nimbus-focus"
          >
            {saved ? <Check className="h-4 w-4 text-celeste" aria-hidden="true" /> : <Bookmark className="h-4 w-4 text-muted" aria-hidden="true" />}
          </button>
        </div>
      </div>

      {/* Selector (bottom right): which featured title, how long until the next, and pause */}
      {count > 1 && (
        <div role="group" aria-label="Featured titles" className="absolute bottom-6 right-6 z-20 flex items-center gap-1 rounded-xl px-2 py-1 nimbus-glass">
          {items.map((it, i) => {
            const on = i === at
            return (
              <button
                key={detailsKey(it)}
                type="button"
                aria-label={`${i + 1} of ${count}: ${it.name}`}
                aria-current={on ? 'true' : undefined}
                onClick={() => setIndex(i)}
                data-nav
                className="group/dot flex h-6 cursor-pointer items-center rounded-full px-0.5 nimbus-focus"
              >
                <span
                  aria-hidden="true"
                  className={`relative block h-2 overflow-hidden rounded-full transition-all duration-200 ${on ? 'w-7 bg-white/25' : 'w-2 bg-white/30 group-hover/dot:bg-white/60'}`}
                >
                  {on && (
                    <span
                      key={at}
                      className="absolute inset-y-0 left-0 w-0 bg-pearl animate-[nimbus-fill_linear_forwards]"
                      style={{ animationDuration: `${ROTATE_MS}ms`, animationPlayState: running ? 'running' : 'paused' }}
                    />
                  )}
                </span>
              </button>
            )
          })}
          <button
            type="button"
            aria-label={userPaused ? 'Resume rotating featured titles' : 'Pause rotating featured titles'}
            aria-pressed={userPaused}
            onClick={() => setUserPaused((p) => !p)}
            className="ml-1 flex h-6 w-6 cursor-pointer items-center justify-center rounded-md text-muted transition-colors hover:bg-white/10 hover:text-pearl nimbus-focus"
          >
            {userPaused ? <Play className="h-3 w-3 fill-current" aria-hidden="true" /> : <Pause className="h-3 w-3 fill-current" aria-hidden="true" />}
          </button>
        </div>
      )}
    </section>
  )
}
