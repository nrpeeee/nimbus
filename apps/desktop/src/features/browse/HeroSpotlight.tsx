import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { Check, Info, Play, Plus } from 'lucide-react'
import { useSelection } from '../../app/selection'
import { useDetails } from '../../services/detailsCache'
import { artUrl } from '../../services/artwork'
import { titleHref, typeLabel } from '../../services/format'
import type { MediaSummary } from '../../services/types'
import { Art } from '../../components/ui'
import { useSaved } from '../../components/TitleActions'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-canvas'
const ROTATE_MS = 9000
const PILL = `inline-flex h-10 items-center justify-center gap-2 whitespace-nowrap rounded-full border border-white/[0.14] bg-white/[0.07] px-4 text-[13px] font-medium text-white backdrop-blur-xl transition-colors hover:bg-white/[0.14] ${FOCUS}`

/**
 * The spotlight stage: up to five featured titles, one at a time, across the full width of the canvas. The title's
 * essentials sit lower-left over the vignette; the switcher (thumbnails with a progress tick) sits lower-right.
 * It rotates on its own while you're looking at it and stops as soon as the pointer or focus is on the stage.
 */
export function HeroSpotlight({ items }: { items: MediaSummary[] }) {
  const { setHero, inspect } = useSelection()
  const nav = useNavigate()
  const [index, setIndex] = useState(0)
  const [paused, setPaused] = useState(false)
  const count = items.length
  const item = items[Math.min(index, count - 1)]

  useEffect(() => {
    setHero(item ?? null)
    return () => setHero(null)
  }, [item, setHero])

  // Auto-advance, unless the viewer is interacting, the window is hidden, or they asked for reduced motion.
  const reduced = useRef(typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches)
  // Pausing keeps what is left of the 9 seconds, so the progress bar and the timer always agree.
  const left = useRef(ROTATE_MS)
  const startedAt = useRef(0)
  useEffect(() => {
    left.current = ROTATE_MS
  }, [index])
  useEffect(() => {
    if (paused || count < 2 || reduced.current) return
    startedAt.current = performance.now()
    const t = window.setTimeout(() => setIndex((i) => (i + 1) % count), left.current)
    return () => {
      window.clearTimeout(t)
      left.current = Math.max(400, left.current - (performance.now() - startedAt.current))
    }
  }, [index, paused, count])
  useEffect(() => {
    const h = () => setPaused(document.hidden)
    document.addEventListener('visibilitychange', h)
    return () => document.removeEventListener('visibilitychange', h)
  }, [])

  const details = useDetails(item ?? null)
  const d = details.data?.details
  const saved = useSaved(item ?? ({} as MediaSummary), details.data?.favorite, true)
  const [logoFailed, setLogoFailed] = useState(false)
  const logo = d?.logo
  useEffect(() => setLogoFailed(false), [logo])
  const go = useCallback((i: number) => setIndex((i + count) % count), [count])
  if (!item) return <div className="min-h-[300px]" aria-hidden="true" />

  const genres = (d?.genres?.length ? d.genres : item.genres).slice(0, 2)
  const year = (item.releaseInfo ?? '').slice(0, 4)
  const meta = [year || null, d?.runtime ?? null].filter(Boolean) as string[]
  const play = () => nav(`${titleHref(item.mediaType, item.id, item.providerId)}${item.providerId ? '&' : '?'}play=1`)

  return (
    <section
      aria-roledescription="carousel"
      aria-label="Featured titles"
      className="relative z-10 flex min-h-[420px] flex-col justify-end pb-8 pt-24 sm:min-h-[500px] lg:min-h-[540px]"
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={() => setPaused(false)}
    >
      {/* a soft radial shade behind the lower-left text, so white type holds up over bright scenes */}
      <div aria-hidden="true" className="pointer-events-none absolute -bottom-10 -left-16 -z-10 h-[115%] w-[min(980px,115%)] bg-[radial-gradient(ellipse_62%_58%_at_30%_66%,rgba(9,10,15,0.82)_0%,rgba(9,10,15,0.55)_42%,rgba(9,10,15,0)_100%)]" />
      <div className="flex flex-wrap items-end justify-between gap-x-10 gap-y-8">
        {/* Lower-left editorial overlay; keyed so each title rises in */}
        <div key={`${item.mediaType}/${item.id}`} className="rise-anim max-w-[640px] animate-[rise-in_600ms_ease-out_both] text-left" aria-live="polite">
          <div className="flex items-center gap-2.5">
            <span className="rounded-full border border-white/20 bg-white/[0.08] px-2.5 py-1 text-[10.5px] font-semibold uppercase tracking-[0.18em] text-white/90 backdrop-blur-md">
              {typeLabel(item.mediaType)}
            </span>
            {item.rating ? (
              <span className="num inline-flex items-center gap-1 text-[13px] font-semibold text-white" aria-label={`Rated ${item.rating.toFixed(1)}`}>
                <span aria-hidden="true" className="text-[#F4F6FB]">★</span>
                {item.rating.toFixed(1)}
              </span>
            ) : null}
            {meta.map((t) => (
              <span key={t} className="num flex items-center gap-2.5 text-[13px] text-ink-2"><span className="text-white/30" aria-hidden="true">·</span>{t}</span>
            ))}
          </div>
          <div className="mt-4 flex min-h-[64px] items-end justify-start">
            {logo && !logoFailed ? (
              <img src={artUrl(logo)} alt={item.name} referrerPolicy="no-referrer" onError={() => setLogoFailed(true)} className="max-h-[96px] w-auto max-w-[420px] select-none object-contain object-left" />
            ) : (
              <h2 className="m-0 block w-full p-0 text-left font-editorial text-[48px] font-normal leading-[1.05] tracking-[-0.02em] text-white [text-indent:0] [text-wrap:pretty] [text-shadow:0_2px_24px_rgba(0,0,0,0.5)] sm:text-[64px] lg:text-[78px]">{item.name}</h2>
            )}
          </div>
          {genres.length > 0 && (
            <ul className="mt-4 flex list-none flex-wrap gap-2 p-0" aria-label="Genres">
              {genres.map((g) => <li key={g} className="rounded-full border border-white/[0.14] px-3 py-1 text-[12px] font-medium text-ink-2">{g}</li>)}
            </ul>
          )}
          <div className="mt-6 flex flex-wrap items-center gap-2.5">
            <button type="button" onClick={play} className={`inline-flex h-11 items-center justify-center gap-2 whitespace-nowrap rounded-full bg-[linear-gradient(180deg,#F9FBFE_0%,#F2F5FA_55%,#E6EBF3_100%)] px-7 text-[14px] font-semibold text-[#090A0F] shadow-[inset_0_1px_0_rgba(255,255,255,0.95),inset_0_-1px_0_rgba(9,10,15,0.08),0_6px_18px_-8px_rgba(242,245,250,0.4)] transition-all duration-200 ease-out hover:-translate-y-0.5 hover:shadow-[inset_0_1px_0_rgba(255,255,255,1),inset_0_-1px_0_rgba(9,10,15,0.08),0_14px_30px_-10px_rgba(242,245,250,0.5)] active:translate-y-0 active:shadow-[inset_0_1px_0_rgba(255,255,255,0.9),0_4px_12px_-8px_rgba(242,245,250,0.4)] ${FOCUS}`}>
              <Play className="h-4 w-4 fill-current" aria-hidden="true" />
              <span>Play</span>
            </button>
            <button type="button" onClick={() => void saved.toggle()} disabled={saved.busy} aria-pressed={saved.saved} className={PILL}>
              {saved.saved ? <Check className="h-4 w-4" aria-hidden="true" /> : <Plus className="h-4 w-4" aria-hidden="true" />}
              <span>{saved.saved ? 'In library' : 'Library'}</span>
            </button>
            <button type="button" onClick={() => inspect(item)} className={PILL}>
              <Info className="h-4 w-4" aria-hidden="true" />
              <span>Details</span>
            </button>
          </div>
        </div>

        {/* Lower-right carousel switcher */}
        {count > 1 && (
          <div className="group/sw ml-auto flex items-end gap-2.5" role="tablist" aria-label="Choose a featured title">
            {items.map((m, i) => {
              const on = i === index
              return (
                <button
                  key={`${m.mediaType}/${m.id}`}
                  type="button"
                  role="tab"
                  aria-selected={on}
                  aria-label={`${m.name} (${i + 1} of ${count})`}
                  onClick={() => go(i)}
                  className={`group relative rounded-lg transition-transform duration-300 ease-out hover:-translate-y-1 ${on ? '' : 'focus-visible:-translate-y-1'} ${FOCUS}`}
                >
                  {/* the title, above the thumbnail: always for the active one, on hover or focus for the rest */}
                  <span
                    aria-hidden="true"
                    className={`pointer-events-none absolute bottom-full right-0 z-10 mb-2 max-w-[220px] translate-y-1 truncate whitespace-nowrap rounded-md border border-white/[0.12] bg-[#090A0F]/80 px-2.5 py-1 text-[11.5px] font-medium text-white opacity-0 shadow-lg backdrop-blur-md transition-all duration-200 group-hover:translate-y-0 group-hover:opacity-100 group-focus-visible:translate-y-0 group-focus-visible:opacity-100 ${on ? 'translate-y-0 opacity-100 group-hover/sw:opacity-0 group-hover:!opacity-100' : ''}`}
                  >
                    {m.name}
                  </span>
                  <span className={`relative block overflow-hidden rounded-lg border bg-white/[0.04] transition-all duration-300 ${on ? 'h-[88px] w-[60px] border-white/70 shadow-[0_10px_30px_-8px_rgba(0,0,0,0.8),0_0_0_1px_rgba(255,255,255,0.15)]' : 'h-[72px] w-[50px] border-white/15 opacity-70 group-hover:border-white/40 group-hover:opacity-100'}`}>
                    <Art src={m.poster} alt="" fallback={m.name} />
                    {on && (
                      <span aria-hidden="true" className="absolute inset-x-0 bottom-0 h-[3px] bg-black/50">
                        <span
                          key={index}
                          className="absolute inset-0 origin-left bg-[linear-gradient(90deg,var(--accent),#C3D0FF)] shadow-[0_0_8px_1px_var(--accent)]"
                          style={reduced.current ? undefined : { animation: `tick-fill ${ROTATE_MS}ms linear both`, animationPlayState: paused ? 'paused' : 'running' }}
                        />
                      </span>
                    )}
                  </span>
                </button>
              )
            })}
          </div>
        )}
      </div>
    </section>
  )
}
