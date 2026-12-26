// The design's player pieces, shared by the overlay drawn over the video and the controls page.
import { useEffect, useRef, useState, type HTMLAttributes, type ReactNode } from 'react'
import { Volume1, Volume2, VolumeX, X } from 'lucide-react'
import { fmtTime, langName, pct } from '../../services/format'
import type { Chapter, PlayerSnapshot, Track } from '../../services/types'
import { useFocusTrap } from '../../components/a11y'
import { seek, setMuted, setVolume, skip } from './controls'

/** Square transport button; `on` marks a panel that is open or a mode that is active. */
export const PBTN =
  'flex h-9 w-9 flex-none cursor-pointer items-center justify-center rounded-lg text-pearl transition-colors hover:bg-white/[0.12] nimbus-focus disabled:cursor-not-allowed disabled:opacity-35'
export const PBTN_ON = 'bg-white/[0.16]'
export const PICON = 'h-[18px] w-[18px]'

/** Button for the header over the video (Back, Menu). */
export const PCIRCLE =
  'flex h-8 w-8 flex-none cursor-pointer items-center justify-center rounded-lg text-pearl transition-colors hover:bg-white/[0.14] nimbus-focus'

/** The header's toggle button (Episodes / Sources). */
export const pill = (on: boolean) =>
  `inline-flex h-8 shrink-0 cursor-pointer items-center gap-2 rounded-lg border px-3 text-[13px] font-medium transition-colors nimbus-focus ${
    on ? 'border-white/25 bg-white/20 text-pearl' : 'text-pearl nimbus-glass-art hover:border-white/20 hover:bg-white/[0.14]'
  }`

export function trackName(t: Track) {
  const parts = [t.title, t.lang ? langName(t.lang) : null].filter(Boolean)
  const unique = [...new Set(parts)]
  return unique.length ? unique.join(' · ') : `Track ${t.id}`
}

/** The design's circular "10" arrows. */
export function SkipTenIcon({ direction }: { direction: 'back' | 'forward' }) {
  const back = direction === 'back'
  return (
    <svg viewBox="0 0 24 24" fill="none" className="h-[19px] w-[19px]" aria-hidden="true">
      <path d={back ? 'M12 5a7 7 0 1 1-6.7 4.9' : 'M12 5a7 7 0 1 0 6.7 4.9'} stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
      <path d={back ? 'M8.5 3.2 5.4 5.2l2.1 2.9' : 'M15.5 3.2 18.6 5.2l-2.1 2.9'} stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
      <text x="12" y="15.2" textAnchor="middle" fill="currentColor" fontSize="7.2" fontWeight="500" fontFamily="JetBrains Mono, monospace">
        10
      </text>
    </svg>
  )
}

/** Find the chapter containing `posMs`, if any. */
export function chapterAt(chapters: Chapter[] | undefined, posMs: number): Chapter | null {
  if (!chapters || chapters.length === 0) return null
  for (let i = 0; i < chapters.length; i++) {
    const ch = chapters[i]
    if (!ch) continue
    const nextStart = chapters[i + 1]?.startMs
    const end = ch.endMs > ch.startMs ? ch.endMs : (nextStart ?? Number.POSITIVE_INFINITY)
    if (posMs >= ch.startMs && posMs < end) return ch
  }
  return null
}

/** Full-width seek bar: buffered band, chapter tick marks, progress, thumb and a time + chapter tooltip while hovering. */
export function SeekBar({ s, chapters }: { s: PlayerSnapshot; chapters?: Chapter[] }) {
  const ref = useRef<HTMLDivElement>(null)
  const [drag, setDrag] = useState<number | null>(null)
  const [hover, setHover] = useState<number | null>(null)
  const frac = (clientX: number) => {
    const r = ref.current!.getBoundingClientRect()
    return Math.min(1, Math.max(0, (clientX - r.left) / r.width))
  }
  const dur = s.durationMs
  const list = chapters ?? s.chapters ?? []
  const shown = drag ?? pct(s.positionMs, dur) / 100
  // How far ahead the player has already downloaded, drawn as a lighter band behind the progress.
  const buffered = dur > 0 ? Math.min(1, (s.positionMs + (s.bufferedMs ?? 0)) / dur) : 0
  const hoveredMs = hover != null && dur > 0 ? hover * dur : null
  const hoveredChapter = hoveredMs != null ? chapterAt(list, hoveredMs) : null
  return (
    <div
      ref={ref}
      role="slider"
      aria-label="Seek"
      aria-valuemin={0}
      aria-valuemax={Math.round(dur / 1000)}
      aria-valuenow={Math.round(s.positionMs / 1000)}
      aria-valuetext={dur > 0 ? `${fmtTime(s.positionMs)} of ${fmtTime(dur)}` : fmtTime(s.positionMs)}
      tabIndex={0}
      className={`group relative flex h-4 w-full items-center rounded-full nimbus-focus ${dur > 0 ? 'cursor-pointer' : 'cursor-default'}`}
      onKeyDown={(e) => {
        // Handled here only: the player's own arrow-key shortcuts (10 s, volume) must not also fire from this control.
        if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') skip(s, -5000)
        else if (e.key === 'ArrowRight' || e.key === 'ArrowUp') skip(s, 5000)
        else if (e.key === 'PageDown') skip(s, -30_000)
        else if (e.key === 'PageUp') skip(s, 30_000)
        else if (e.key === 'Home' && dur > 0) seek(0).catch(() => {})
        else if (e.key === 'End' && dur > 0) seek(Math.max(0, dur - 1000)).catch(() => {})
        else return
        e.preventDefault()
        e.stopPropagation()
      }}
      onPointerDown={(e) => {
        if (dur <= 0) return
        ;(e.target as HTMLElement).setPointerCapture(e.pointerId)
        setDrag(frac(e.clientX))
      }}
      onPointerMove={(e) => {
        if (dur <= 0) return
        const f = frac(e.clientX)
        setHover(f)
        if (drag != null) setDrag(f)
      }}
      onPointerUp={(e) => {
        if (drag == null) return
        const f = frac(e.clientX)
        setDrag(null)
        seek(f * dur).catch(() => {})
      }}
      onPointerCancel={() => setDrag(null)}
      onPointerLeave={() => setHover(null)}
    >
      <div className="relative h-1 w-full overflow-hidden rounded-full bg-white/20">
        <div className="absolute inset-y-0 left-0 bg-white/25" style={{ width: `${buffered * 100}%` }} />
        <div className="absolute inset-y-0 left-0 bg-accent" style={{ width: `${shown * 100}%` }} />
        {dur > 0 &&
          list.map((ch) => {
            if (ch.startMs <= 0 || ch.startMs >= dur) return null
            const left = (ch.startMs / dur) * 100
            const tone = ch.kind === 'intro' || ch.kind === 'recap' ? 'bg-amber-300/90' : ch.kind === 'credits' ? 'bg-white/75' : 'bg-black/75'
            return (
              <span
                key={`${ch.startMs}-${ch.title ?? ''}`}
                aria-hidden="true"
                className={`pointer-events-none absolute inset-y-0 w-[2px] -translate-x-1/2 ${tone}`}
                style={{ left: `${left}%` }}
              />
            )
          })}
      </div>
      <div
        className={`pointer-events-none absolute top-1/2 h-3.5 w-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-pearl transition-opacity ${drag != null ? 'opacity-100' : 'opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100'}`}
        style={{ left: `${shown * 100}%` }}
      />
      {hover != null && hoveredMs != null && (
        <div
          className="pointer-events-none absolute bottom-5 max-w-[16rem] -translate-x-1/2 truncate rounded-md bg-canvas/90 px-2 py-0.5 text-[11px] font-medium tabular-nums text-pearl"
          style={{ left: `${Math.min(92, Math.max(8, hover * 100))}%` }}
        >
          {fmtTime(hoveredMs)}
          {hoveredChapter?.title ? ` · ${hoveredChapter.title}` : ''}
        </div>
      )}
    </div>
  )
}

/** Mute button and volume slider (0 to `max`). `showValue` adds the percentage after the slider. */
export function VolumeControl({ volume, muted, max = 130, showValue, fail }: { volume: number; muted: boolean; max?: number; showValue?: boolean; fail: (e: unknown) => void }) {
  const level = muted ? 0 : Math.round(volume)
  const fill = (Math.min(max, level) / max) * 100
  const Glyph = level === 0 ? VolumeX : level < 50 ? Volume1 : Volume2
  return (
    <div className="flex items-center gap-2">
      <button type="button" className={PBTN} onClick={() => setMuted(!muted).catch(fail)} aria-label={muted ? 'Unmute' : 'Mute'} aria-pressed={muted}>
        <Glyph className="h-4 w-4" aria-hidden="true" />
      </button>
      <input
        type="range"
        min={0}
        max={max}
        step={1}
        value={Math.round(volume)}
        aria-label="Volume"
        aria-valuetext={`${Math.round(volume)}%${muted ? ', muted' : ''}`}
        onChange={(e) => setVolume(Number(e.target.value)).catch(fail)}
        style={{ background: `linear-gradient(to right, var(--color-pearl) ${fill}%, rgba(255,255,255,0.22) ${fill}%)` }}
        className="h-1 w-24 cursor-pointer appearance-none rounded-full nimbus-focus [&::-webkit-slider-thumb]:h-3 [&::-webkit-slider-thumb]:w-3 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:bg-pearl [&::-moz-range-thumb]:h-3 [&::-moz-range-thumb]:w-3 [&::-moz-range-thumb]:rounded-full [&::-moz-range-thumb]:border-0 [&::-moz-range-thumb]:bg-pearl"
      />
      {showValue && <span className="w-10 text-[11px] tabular-nums text-muted">{Math.round(volume)}%</span>}
    </div>
  )
}

const STEP = 'cursor-pointer rounded-lg bg-white/[0.05] px-2.5 py-1.5 text-[11px] font-medium tabular-nums text-mist transition-colors hover:bg-white/[0.1] hover:text-pearl nimbus-focus'

/** Earlier / later buttons around a value, with Reset when it isn't zero. */
export function DelayStepper({ label, valueMs, step, unit, onSet, earlier, later }: {
  label: string
  valueMs: number
  step: number
  unit: 's' | 'ms'
  onSet: (ms: number) => void
  earlier: string
  later: string
}) {
  const shown = unit === 's' ? `${(valueMs / 1000).toFixed(1)}s` : `${Math.round(valueMs)} ms`
  const stepText = unit === 's' ? `${(step / 1000).toFixed(1)}s` : `${step}ms`
  return (
    <div className="flex flex-wrap items-center gap-1.5 pt-1">
      <span className="mr-auto text-xs font-medium text-muted">{label}</span>
      <button type="button" data-nav className={STEP} onClick={() => onSet(valueMs - step)}>
        −{stepText}<span className="sr-only"> {earlier}</span>
      </button>
      <span className="min-w-[3.5rem] text-center text-xs font-medium tabular-nums text-pearl" aria-live="polite">{shown}</span>
      <button type="button" data-nav className={STEP} onClick={() => onSet(valueMs + step)}>
        +{stepText}<span className="sr-only"> {later}</span>
      </button>
      {valueMs !== 0 && (
        <button type="button" data-nav className="cursor-pointer rounded-lg px-2 py-1.5 text-[11px] font-medium text-muted hover:text-pearl nimbus-focus" onClick={() => onSet(0)}>
          Reset<span className="sr-only"> {label.toLowerCase()}</span>
        </button>
      )}
    </div>
  )
}

/** A radio-style choice in a panel (audio track, subtitle, quality, device). */
export function Option({ on, onClick, disabled, children, aside, dashed }: {
  on?: boolean
  onClick: () => void
  disabled?: boolean
  children: ReactNode
  aside?: ReactNode
  dashed?: boolean
}) {
  return (
    <button
      type="button"
      data-nav
      aria-pressed={on === undefined ? undefined : on}
      onClick={onClick}
      disabled={disabled}
      className={`flex w-full cursor-pointer items-center gap-3 rounded-lg border px-3 py-2 text-left text-xs transition-colors nimbus-focus disabled:cursor-not-allowed disabled:opacity-50 ${
        on ? 'border-white/15 bg-white/[0.1] text-pearl' : `${dashed ? 'border-dashed border-white/15' : 'border-white/[0.06]'} bg-white/[0.03] text-mist hover:bg-white/[0.07]`
      }`}
    >
      <span aria-hidden="true" className={`flex h-3.5 w-3.5 flex-none items-center justify-center rounded-full border ${on ? 'border-accent' : 'border-white/30'} ${dashed ? 'border-dashed' : ''}`}>
        {on && <span className="h-1.5 w-1.5 rounded-full bg-accent" />}
      </span>
      <span className="min-w-0 flex-1">{children}</span>
      {aside}
    </button>
  )
}

export function PanelHeading({ icon, children }: { icon?: ReactNode; children: ReactNode }) {
  return (
    <h3 className="flex items-center gap-2 pt-1 text-xs font-medium text-muted">
      {icon}
      {children}
    </h3>
  )
}

/**
 * The design's popover panel: glass card above the control bar with a title and a close button. Escape closes it
 * (first, in the capture phase, so the player underneath doesn't also act on the key) and focus moves into it.
 */
export function Panel({ title, onClose, children, label, className = '', ...rest }: {
  title: ReactNode
  onClose: () => void
  children: ReactNode
  label: string
  className?: string
} & HTMLAttributes<HTMLDivElement>) {
  const ref = useRef<HTMLDivElement>(null)
  const close = useRef(onClose)
  close.current = onClose
  useFocusTrap(ref, '[aria-pressed="true"], button:not([data-close])')
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.isComposing) return
      // A dialog over the player (the report form, the command palette) is on top: the key is its to handle.
      const overlay = document.querySelector('[data-overlay]')
      if (overlay && !ref.current?.contains(overlay)) return
      e.preventDefault()
      e.stopPropagation()
      close.current()
    }
    window.addEventListener('keydown', h, true)
    return () => {
      window.removeEventListener('keydown', h, true)
    }
  }, [])
  return (
    <div
      ref={ref}
      role="dialog"
      aria-modal="true"
      aria-label={label}
      data-nav-scope
      {...rest}
      className={`z-30 max-h-[min(55vh,calc(100vh-12rem))] w-80 space-y-2 overflow-y-auto rounded-xl p-4 shadow-float nimbus-glass-elevated no-scrollbar animate-pop sm:w-96 ${className}`}
    >
      <div className="flex items-center justify-between border-b border-white/[0.08] pb-2">
        <h2 className="text-sm font-medium text-pearl">{title}</h2>
        <button type="button" data-close data-nav onClick={onClose} aria-label="Close panel" className="cursor-pointer rounded-lg p-1 text-muted hover:text-pearl nimbus-focus">
          <X className="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
      {children}
    </div>
  )
}
