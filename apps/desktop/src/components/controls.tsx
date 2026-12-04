import type { InputHTMLAttributes, ReactNode } from 'react'
import { Search } from 'lucide-react'
import { SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON } from './glass'

/** The design's on/off switch: a native checkbox (so it is a real form control) drawn as a pill. */
export function Switch({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean
  onChange: (v: boolean) => void
  /** Read out for the switch when no visible label wraps it. */
  label?: string
  disabled?: boolean
}) {
  return (
    <span className="relative inline-flex flex-none">
      <input
        type="checkbox"
        role="switch"
        checked={checked}
        disabled={disabled}
        aria-label={label}
        onChange={(e) => onChange(e.target.checked)}
        className="peer absolute inset-0 z-10 cursor-pointer opacity-0 disabled:cursor-not-allowed"
      />
      <span
        aria-hidden="true"
        className="relative h-5 w-9 rounded-full bg-white/15 transition-colors peer-checked:bg-celeste peer-disabled:opacity-50 peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-celeste after:absolute after:left-0.5 after:top-0.5 after:h-4 after:w-4 after:rounded-full after:bg-pearl after:transition-transform peer-checked:after:translate-x-4"
      />
    </span>
  )
}

/** A glass row with a label on the left and a switch on the right; the whole row toggles it. */
export function SwitchRow({ checked, onChange, children }: { checked: boolean; onChange: (v: boolean) => void; children: ReactNode }) {
  return (
    <label className="flex cursor-pointer items-center justify-between gap-4 rounded-xl px-4 py-3 nimbus-glass">
      <span className="text-sm text-pearl">{children}</span>
      <Switch checked={checked} onChange={onChange} />
    </label>
  )
}

/** Pick one of a few options, as the design's segmented control. */
export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T
  options: readonly (readonly [T, string])[]
  onChange: (v: T) => void
  label: string
}) {
  return (
    <div role="group" aria-label={label} className={SEGMENTS}>
      {options.map(([v, l]) => (
        <button key={v} type="button" aria-pressed={value === v} onClick={() => onChange(v)} className={`${SEGMENT} ${value === v ? SEGMENT_ON : SEGMENT_IDLE}`}>
          {l}
        </button>
      ))}
    </div>
  )
}

/** Glass text input; `className` sizes it. */
export function TextField({ className = '', ...rest }: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      {...rest}
      className={`rounded-xl bg-white/[0.04] px-3.5 py-2 text-sm text-pearl outline-none transition-colors placeholder:text-faint border border-white/10 hover:border-white/20 focus-visible:border-celeste/60 focus-visible:ring-2 focus-visible:ring-celeste/30 disabled:opacity-50 ${className}`}
    />
  )
}

/** A filter box with the search glyph. */
export function SearchField({ value, onChange, label, placeholder, className = '' }: { value: string; onChange: (v: string) => void; label: string; placeholder?: string; className?: string }) {
  return (
    <div className={`relative ${className}`}>
      <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted" aria-hidden="true" />
      <TextField type="search" value={value} onChange={(e) => onChange(e.target.value)} aria-label={label} placeholder={placeholder} className="w-full py-2 pl-9 text-xs" />
    </div>
  )
}
