// The small editors the settings tabs share.
import { useEffect, useRef, useState } from 'react'
import { langName } from '../../services/format'
import type { Settings } from '../../services/types'
import * as Icon from '../../components/Icons'
import { SUBTITLE_COLORS } from './choices'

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
  return (
    <div className="range-field">
      <input
        className="slider"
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
      />
      <span className="val">{format(draft)}</span>
    </div>
  )
}


/** A color picker that saves when you close it, not on every shade you drag through. */
export function ColorPicker({ value, onCommit }: { value: string; onCommit: (c: string) => void }) {
  const [draft, setDraft] = useState(value)
  useEffect(() => setDraft(value), [value])
  return (
    <span className="color-field">
      {SUBTITLE_COLORS.map((c) => (
        <button
          key={c.v}
          type="button"
          className={`swatch${value.toUpperCase() === c.v ? ' on' : ''}`}
          style={{ background: c.v }}
          title={c.label}
          aria-label={c.label}
          aria-pressed={value.toUpperCase() === c.v}
          onClick={() => onCommit(c.v)}
        />
      ))}
      <input type="color" className="swatch-input" value={draft} aria-label="Custom subtitle color" onChange={(e) => setDraft(e.target.value)} onBlur={() => draft.toUpperCase() !== value.toUpperCase() && onCommit(draft.toUpperCase())} />
    </span>
  )
}

export function SubtitlePreview({ s }: { s: Settings }) {
  const px = (22 * s.subtitleSizePercent) / 100
  const o = s.subtitleOutline
  const outline = o > 0 ? [`0 0 ${Math.max(1, o / 2)}px #000`, `0 0 ${Math.max(1, o / 2)}px #000`, `0 0 ${o}px #000`] : []
  const shadow = s.subtitleShadow > 0 ? [`${s.subtitleShadow}px ${s.subtitleShadow}px ${Math.max(1, s.subtitleShadow / 2)}px rgba(0,0,0,.9)`] : []
  return (
    <div className="sub-preview" aria-hidden>
      <span
        style={{
          fontSize: px,
          color: s.subtitleColor,
          fontFamily: s.subtitleFont ? `"${s.subtitleFont}", sans-serif` : undefined,
          textShadow: [...outline, ...shadow].join(', ') || undefined,
          background: s.subtitleBackground ? 'rgba(0,0,0,.6)' : undefined,
          marginBottom: `${(100 - s.subtitlePosition) * 0.9}px`,
        }}
      >
        Sample subtitle text
      </span>
    </div>
  )
}

export function LangEditor({ value, onChange, label }: { value: string[]; onChange: (v: string[]) => void; label: string }) {
  const [draft, setDraft] = useState('')
  const add = () => {
    const code = draft.trim().toLowerCase()
    if (!code || value.includes(code)) return setDraft('')
    onChange([...value, code])
    setDraft('')
  }
  return (
    <div className="lang-editor">
      {value.length === 0 && <span className="faint" style={{ fontSize: 13 }}>None</span>}
      {value.map((l) => (
        <span key={l} className="chip accent">
          {langName(l)} <span className="mono chip-code">{l}</span>
          <button onClick={() => onChange(value.filter((x) => x !== l))} aria-label={`Remove ${l}`} style={{ display: 'grid' }}><Icon.X width={12} /></button>
        </span>
      ))}
      <input className="input" value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && add()} placeholder="en" maxLength={8} aria-label={`${label} language code`} />
      <button className="btn sm" onClick={add} disabled={!draft.trim()} aria-label={`Add ${label} language`}><Icon.Plus /></button>
    </div>
  )
}
