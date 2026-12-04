// The design's settings card: a glass panel of rows, each a label and help text on the left and its control on the right.
import type { ReactNode, SelectHTMLAttributes } from 'react'
import { SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON } from '../../components/glass'

export function Group({ title, intro, extra, id, children }: { title: string; intro?: ReactNode; extra?: ReactNode; id?: string; children: ReactNode }) {
  const headId = `${id ?? title.toLowerCase().replace(/\W+/g, '-')}-title`
  return (
    <section id={id} aria-labelledby={headId} className="overflow-hidden rounded-[18px] nimbus-glass">
      <header className="border-b border-white/[0.06] px-5 pb-4 pt-5">
        <div className="flex flex-wrap items-center gap-3">
          <h2 id={headId} className="font-display text-lg font-semibold tracking-tight text-pearl">{title}</h2>
          {extra}
        </div>
        {intro && <p className="mt-1.5 max-w-2xl text-xs leading-relaxed text-muted">{intro}</p>}
      </header>
      <div className="divide-y divide-white/[0.06]">{children}</div>
    </section>
  )
}

/** One setting. `top` aligns the control with the label instead of centering it (for tall controls). */
export function Row({ label, labelId, help, children, top }: { label: ReactNode; labelId?: string; help?: ReactNode; children?: ReactNode; top?: boolean }) {
  return (
    <div className={`flex flex-col gap-3 p-5 sm:flex-row sm:justify-between sm:gap-6 ${top ? 'sm:items-start' : 'sm:items-center'}`}>
      <div className="min-w-0 sm:max-w-md">
        <h3 id={labelId} className="text-sm font-semibold text-pearl">{label}</h3>
        {help && <div className="mt-0.5 text-xs leading-relaxed text-muted">{help}</div>}
      </div>
      {children && <div className="flex flex-none flex-wrap items-center gap-2 sm:justify-end">{children}</div>}
    </div>
  )
}

/** The design's dark select. */
export function Select({ className = '', ...rest }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select
      {...rest}
      className={`max-w-[18rem] cursor-pointer rounded-xl border border-white/[0.08] bg-[#090A0F] px-3.5 py-2 text-xs font-medium text-pearl nimbus-focus ${className}`}
    />
  )
}

/** A segmented control over any values (numbers, null, booleans), compared with ===. */
export function Choice<T>({ value, options, onChange, label, labelledBy }: {
  value: T
  options: readonly { v: T; label: string }[]
  onChange: (v: T) => void
  label?: string
  labelledBy?: string
}) {
  return (
    <div role="group" aria-label={label} aria-labelledby={labelledBy} className={`${SEGMENTS} flex-wrap`}>
      {options.map((o) => (
        <button key={o.label} type="button" aria-pressed={value === o.v} onClick={() => onChange(o.v)} className={`${SEGMENT} ${value === o.v ? SEGMENT_ON : SEGMENT_IDLE}`}>
          {o.label}
        </button>
      ))}
    </div>
  )
}

export const TAG = 'inline-flex items-center gap-1 rounded-md border border-white/10 bg-white/[0.05] px-1.5 py-0.5 text-[11px] font-medium text-mist'
export const TAG_ACCENT = 'inline-flex items-center gap-1 rounded-md border border-celeste/40 bg-celeste/15 px-1.5 py-0.5 text-[11px] font-medium text-celeste-soft'
export const TAG_WARN = 'inline-flex items-center gap-1.5 rounded-md border border-warn/40 bg-warn/10 px-2 py-1 text-[11px] font-medium text-warn'
export const BTN_DANGER_SM =
  'inline-flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-xl bg-danger px-4 py-2 text-xs font-semibold text-canvas transition-colors hover:bg-danger/90 nimbus-focus disabled:cursor-not-allowed disabled:opacity-50'
export const BTN_DANGER_GLASS_SM =
  'inline-flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-xl border border-danger/40 bg-danger/10 px-3.5 py-2 text-xs font-semibold text-danger transition-colors hover:bg-danger/20 nimbus-focus disabled:cursor-not-allowed disabled:opacity-50'
export const KBD = 'rounded-md border border-white/15 bg-white/[0.06] px-1.5 py-0.5 font-mono text-[11px] text-pearl'
