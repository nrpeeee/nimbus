// The small editors the settings tabs share.
import { useEffect, useRef, useState } from 'react'
import { Plus, X } from 'lucide-react'
import { langName } from '../../services/format'
import type { Settings } from '../../services/types'
import { BTN_ICON } from '../../components/glass'
import { TextField } from '../../components/controls'
import { SUBTITLE_COLORS } from './choices'
import { TAG } from './rows'

/** A slider that only saves when it is let go, so dragging it doesn't write settings on every pixel. */
export function RangeField({ value, min, max, step = 1, format, onCommit, label }: {
  value: number
  min: number
  max: number
  step?: number
  format: (n: number) => string
  onCommit: (n: number) => void
  label: string
}) {
  const [draft, setDraft] = useState(value)
  // What was last sent. `value` only catches up after the save finishes, so letting go of the slider and then
  // leaving it would otherwise save the same number twice.
  const committed = useRef(value)
  useEffect(() => {
    setDraft(value)
    committed.current = value
  }, [value])
  const commit = () => {
    if (draft === committed.current) return
    committed.current = draft
    onCommit(draft)
  }
  const pct = max > min ? ((draft - min) / (max - min)) * 100 : 0
  return (
    <div className="flex items-center gap-3">
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={draft}
        aria-label={label}
        onChange={(e) => setDraft(Number(e.target.value))}
        onPointerUp={commit}
        onKeyUp={commit}
        onBlur={commit}
        style={{ background: `linear-gradient(to right, var(--color-accent) ${pct}%, rgba(255,255,255,0.12) ${pct}%)` }}
        className="h-1.5 w-44 cursor-pointer appearance-none rounded-full nimbus-focus [&::-webkit-slider-thumb]:h-4 [&::-webkit-slider-thumb]:w-4 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:bg-pearl [&::-webkit-slider-thumb]:shadow-[0_1px_2px_rgba(0,0,0,0.4)] [&::-moz-range-thumb]:h-4 [&::-moz-range-thumb]:w-4 [&::-moz-range-thumb]:rounded-full [&::-moz-range-thumb]:border-0 [&::-moz-range-thumb]:bg-pearl"
      />
      <span className="min-w-[6.5rem] text-right text-xs font-medium tabular-nums text-mist">{format(draft)}</span>
    </div>
  )
}

/** A color picker that saves when you close it, not on every shade you drag through. */
export function ColorPicker({ value, onCommit }: { value: string; onCommit: (c: string) => void }) {
  const [draft, setDraft] = useState(value)
  useEffect(() => setDraft(value), [value])
  // React's onChange follows every shade; the native `change` event is the one sent when the color dialog closes.
  const input = useRef<HTMLInputElement>(null)
  const latest = useRef({ value, onCommit })
  latest.current = { value, onCommit }
  const commit = (c: string) => {
    if (c.toUpperCase() !== latest.current.value.toUpperCase()) latest.current.onCommit(c.toUpperCase())
  }
  useEffect(() => {
    const el = input.current
    if (!el) return
    const done = () => commit(el.value)
    el.addEventListener('change', done)
    return () => el.removeEventListener('change', done)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  const ring = 'outline-2 outline-offset-2 outline-pearl focus-visible:outline-accent'
  return (
    <span role="group" aria-label="Subtitle color" className="flex items-center gap-2">
      {SUBTITLE_COLORS.map((c) => {
        const on = value.toUpperCase() === c.v
        return (
          <button
            key={c.v}
            type="button"
            title={c.label}
            aria-label={c.label}
            aria-pressed={on}
            onClick={() => onCommit(c.v)}
            style={{ background: c.v }}
            className={`h-6 w-6 cursor-pointer rounded-full border border-black/20 nimbus-focus ${on ? ring : ''}`}
          />
        )
      })}
      <input
        ref={input}
        type="color"
        value={draft}
        aria-label="Custom subtitle color"
        title="Custom color"
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => commit(draft)}
        className={`h-7 w-9 cursor-pointer rounded-lg border border-white/15 bg-transparent p-0.5 nimbus-focus ${SUBTITLE_COLORS.some((c) => c.v === value.toUpperCase()) ? '' : ring}`}
      />
    </span>
  )
}

/** A still frame with sample text drawn the way the player will draw it. */
export function SubtitlePreview({ s }: { s: Settings }) {
  const px = (22 * s.subtitleSizePercent) / 100
  const o = s.subtitleOutline
  const outline = o > 0 ? [`0 0 ${Math.max(1, o / 2)}px #000`, `0 0 ${Math.max(1, o / 2)}px #000`, `0 0 ${o}px #000`] : []
  const shadow = s.subtitleShadow > 0 ? [`${s.subtitleShadow}px ${s.subtitleShadow}px ${Math.max(1, s.subtitleShadow / 2)}px rgba(0,0,0,.9)`] : []
  return (
    <div
      aria-hidden
      className="relative flex aspect-video w-full max-w-sm items-end justify-center overflow-hidden rounded-lg border border-white/[0.08] bg-[linear-gradient(180deg,#4a4642_0%,#2a2826_60%,#1a1918_100%)] sm:w-80"
    >
      <span
        className="rounded px-1.5 text-center leading-snug"
        style={{
          fontSize: px,
          color: s.subtitleColor,
          fontFamily: s.subtitleFont ? `"${s.subtitleFont}", sans-serif` : undefined,
          textShadow: [...outline, ...shadow].join(', ') || undefined,
          background: s.subtitleBackground ? 'rgba(0,0,0,.6)' : undefined,
          marginBottom: `${(100 - s.subtitlePosition) * 0.9 + 8}px`,
        }}
      >
        Sample subtitle text
      </span>
    </div>
  )
}

/** An ordered list of language codes: tags to remove, a box to add. */
export function LangEditor({ value, onChange, label }: { value: string[]; onChange: (v: string[]) => void; label: string }) {
  const [draft, setDraft] = useState('')
  const add = () => {
    const code = draft.trim().toLowerCase()
    if (!code || value.includes(code)) return setDraft('')
    onChange([...value, code])
    setDraft('')
  }
  return (
    <div className="flex max-w-sm flex-wrap items-center gap-2 sm:justify-end">
      {value.length === 0 && <span className="text-xs text-muted">None</span>}
      {value.map((l) => (
        <span key={l} className={`${TAG} h-7 px-2!`}>
          {langName(l)} <span className="font-mono text-[11px] opacity-70">{l}</span>
          <button type="button" onClick={() => onChange(value.filter((x) => x !== l))} aria-label={`Remove ${l}`} className="-mr-1.5 flex h-6 w-6 cursor-pointer items-center justify-center rounded opacity-80 hover:text-pearl hover:opacity-100 nimbus-focus">
            <X className="h-3 w-3" aria-hidden="true" />
          </button>
        </span>
      ))}
      <span className="flex items-center gap-1.5">
        <TextField
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && add()}
          placeholder="en"
          maxLength={8}
          aria-label={`${label} language code`}
          className="w-16"
        />
        <button type="button" className={BTN_ICON} onClick={add} disabled={!draft.trim()} aria-label={`Add ${label} language`}>
          <Plus className="h-4 w-4" aria-hidden="true" />
        </button>
      </span>
    </div>
  )
}
