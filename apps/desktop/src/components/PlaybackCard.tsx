import { useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { Play, SkipForward, X } from 'lucide-react'
import { api, isAppError } from '../services/api'
import { useBusyToast, usePlayerActions, useSettings, useToast } from '../app/state'
import { useSelection } from '../app/selection'
import { useDetails } from '../services/detailsCache'
import { titleHref } from '../services/format'
import { tintOf } from '../services/artwork'
import { hoverAmbient } from '../services/ambient'
import type { PlayableRef, Video, WatchEntry } from '../services/types'
import { Art, Spinner } from './ui'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2'

/** "1h 13m left", "41m left", "Under a minute left". */
export function timeLeft(positionMs: number, durationMs: number): string {
  const left = Math.max(0, durationMs - positionMs)
  const min = Math.round(left / 60000)
  if (durationMs <= 0) return ''
  if (min < 1) return 'Under a minute left'
  const h = Math.floor(min / 60)
  const m = min % 60
  return `${h > 0 ? `${h}h ${m}m` : `${m}m`} left`
}

/** "S1 · E11" for the card badge. */
const badge = (season?: number | null, episode?: number | null) => (season == null || episode == null ? null : `S${season} · E${episode}`)

/** Episodes in watching order (specials last). */
const inOrder = (videos: Video[]) =>
  [...videos].sort((a, b) => ((a.season || 99) - (b.season || 99)) || ((a.episode ?? 0) - (b.episode ?? 0)))

/**
 * One card of the Playback Deck (Discover and the Up Next view): a widescreen still with a gradient scrim carrying the episode badge, title and time
 * left, and a glowing progress line flush along the bottom. Hovering (or focusing) reveals Play, Next episode and a
 * remove button, so the queue can be run and trimmed without opening the title.
 */
export function PlaybackCard({ entry, onHide, onOpen, className = 'w-[min(344px,80vw)] shrink-0 snap-start' }: { entry: WatchEntry; onHide?: () => void; onOpen?: () => void; className?: string }) {
  const { summary: s, progress: p } = entry
  const { selected, inspect } = useSelection()
  const { settings } = useSettings()
  const { play } = usePlayerActions()
  const toast = useToast()
  const nav = useNavigate()
  const details = useDetails(s)
  const d = details.data?.details
  const [busy, setBusy] = useState(false)
  useBusyToast(busy, 'Finding a working source… slow providers can take up to 40 seconds.')
  const running = useRef(false)
  const hovering = useRef(false)
  useEffect(() => () => { if (hovering.current) hoverAmbient(null) }, [])

  const isSeries = s.mediaType === 'series'
  const ordered = useMemo(() => inOrder(d?.videos ?? []), [d?.videos])
  const at = isSeries ? ordered.findIndex((v) => v.id === p.key.videoId) : -1
  const video = at >= 0 ? ordered[at] : undefined
  const next = at >= 0 ? ordered[at + 1] : undefined
  const image = details.settled ? (video?.thumbnail ?? d?.background ?? s.poster) : undefined
  const isSelected = selected?.id === s.id && selected.mediaType === s.mediaType
  const pct = p.durationMs > 0 ? Math.min(100, Math.max(0, (p.positionMs / p.durationMs) * 100)) : 0
  const left = timeLeft(p.positionMs, p.durationMs)
  const ep = video ? badge(video.season, video.episode) : null
  const epTitle = video?.title ?? entry.videoTitle ?? null

  const href = titleHref(s.mediaType, s.id, s.providerId)
  const startOver = (target: PlayableRef) => nav(`${href}${href.includes('?') ? '&' : '?'}play=1${target.videoId ? `&v=${encodeURIComponent(target.videoId)}` : ''}`)
  /** Plays straight from the deck when quick play is on; otherwise hands over to the title page, which opens its sources. */
  const run = async (target: PlayableRef) => {
    if (running.current) return
    if (!settings?.quickPlay) return startOver(target)
    running.current = true
    setBusy(true)
    try {
      const res = await api.streams(target)
      const best = res.streams.find((x) => x.playable)
      if (!best) return startOver(target)
      if (await play(best.id, false)) nav('/player')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not load sources')
    } finally {
      running.current = false
      setBusy(false)
    }
  }
  const current: PlayableRef = isSeries ? { mediaType: 'series', id: s.id, videoId: p.key.videoId } : { mediaType: s.mediaType, id: s.id }
  const stop = (fn: () => void) => (e: { stopPropagation: () => void }) => { e.stopPropagation(); fn() }
  const CIRCLE = `flex items-center justify-center rounded-full border border-white/[0.18] bg-white/[0.14] text-white backdrop-blur-xl transition-all duration-150 hover:scale-105 hover:bg-white/[0.26] ${FOCUS} focus-visible:ring-offset-black`

  return (
    <div
      className={`group ${className}`}
      onMouseEnter={() => { hovering.current = true; void tintOf(image ?? s.poster).then((t) => hovering.current && hoverAmbient(t)) }}
      onMouseLeave={() => { hovering.current = false; hoverAmbient(null) }}
    >
      <div
        className={`relative aspect-video overflow-hidden rounded-2xl bg-ink/[0.04] transition-transform duration-300 ease-out group-focus-within:scale-[1.025] group-hover:scale-[1.025] ${
          isSelected ? 'ring-2 ring-accent/80' : 'ring-1 ring-white/[0.1]'
        } shadow-[0_18px_40px_-22px_rgba(0,0,0,0.8)] group-hover:shadow-[0_26px_50px_-20px_rgba(0,0,0,0.9)]`}
      >
        <button
          type="button"
          aria-label={`${s.name}${ep ? `, ${ep}` : ''}${left ? `, ${left}` : ''}. Show details`}
          aria-pressed={isSelected}
          onClick={() => (onOpen ? onOpen() : inspect(s))}
          className={`absolute inset-0 block h-full w-full text-left ${FOCUS} focus-visible:ring-offset-canvas`}
        >
          {details.settled ? <Art src={image} alt="" fallback={s.name} /> : <div className="skel h-full w-full" aria-hidden="true" />}
        </button>

        {/* gradient scrim: light on top for the badge, deep at the bottom for the text */}
        <div aria-hidden="true" className="pointer-events-none absolute inset-0 bg-[linear-gradient(180deg,rgba(9,10,15,0.5)_0%,rgba(9,10,15,0)_30%,rgba(9,10,15,0.15)_48%,rgba(9,10,15,0.92)_100%)] transition-opacity duration-300 group-hover:opacity-100" />
        <div aria-hidden="true" className="pointer-events-none absolute inset-0 bg-[#090A0F]/0 transition-colors duration-300 group-focus-within:bg-[#090A0F]/35 group-hover:bg-[#090A0F]/35" />

        {ep && (
          <span className="num pointer-events-none absolute left-3 top-3 z-10 rounded-full border border-white/20 bg-black/40 px-2.5 py-1 text-[11px] font-semibold tracking-[0.04em] text-white backdrop-blur-md">{ep}</span>
        )}

        <div className="pointer-events-none absolute inset-x-3.5 bottom-[14px] z-10 flex items-end justify-between gap-3">
          <div className="min-w-0">
            <p className="truncate text-[11px] font-semibold uppercase tracking-[0.12em] text-white/65">{s.name}</p>
            <p className="mt-0.5 truncate text-[15px] font-semibold leading-tight text-white [text-shadow:0_1px_8px_rgba(0,0,0,0.6)]">{epTitle ?? s.name}</p>
          </div>
          {left && <span className="num shrink-0 pb-0.5 text-[12px] font-medium text-white/85">{left}</span>}
        </div>

        {/* hover controls */}
        <div className="pointer-events-none absolute inset-0 z-20 flex items-center justify-center gap-3 opacity-0 transition-opacity duration-200 group-focus-within:opacity-100 group-hover:opacity-100">
          <button type="button" aria-label={`Play ${s.name}${ep ? ` ${ep}` : ''}`} onClick={stop(() => void run(current))} disabled={busy} className={`pointer-events-auto h-14 w-14 ${CIRCLE}`}>
            {busy ? <Spinner small /> : <Play className="ml-0.5 h-6 w-6 fill-current" aria-hidden="true" />}
          </button>
          {next && (
            <button type="button" aria-label={`Play next episode, ${badge(next.season, next.episode) ?? next.title}`} title={`Next: ${badge(next.season, next.episode) ?? ''} ${next.title}`.trim()} onClick={stop(() => void run({ mediaType: 'series', id: s.id, videoId: next.id }))} disabled={busy} className={`pointer-events-auto h-10 gap-1.5 px-4 text-[12.5px] font-medium ${CIRCLE}`}>
              <SkipForward className="h-4 w-4 fill-current" aria-hidden="true" /> Next
            </button>
          )}
        </div>
        {onHide && <button
          type="button"
          aria-label={`Remove ${s.name} from Continue Watching`}
          title="Remove from row"
          onClick={stop(onHide)}
          className={`absolute right-2.5 top-2.5 z-30 flex h-8 w-8 items-center justify-center rounded-full border border-white/[0.16] bg-black/50 text-white/90 opacity-0 backdrop-blur-md transition-all duration-150 hover:bg-black/75 hover:text-white focus-visible:opacity-100 group-focus-within:opacity-100 group-hover:opacity-100 ${FOCUS} focus-visible:ring-offset-black`}
        >
          <X className="h-4 w-4" aria-hidden="true" />
        </button>}

        {p.durationMs > 0 && (
          <div role="progressbar" aria-label={`${s.name} playback progress`} aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100} className="pointer-events-none absolute inset-x-0 bottom-0 z-30 h-1 bg-white/20">
            <div className="h-full rounded-r-full bg-[linear-gradient(90deg,var(--accent),#B6C4FF)] shadow-[0_0_12px_2px_var(--accent),0_0_3px_#fff] transition-[width] duration-300" style={{ width: `${pct}%` }} />
          </div>
        )}
      </div>
    </div>
  )
}

