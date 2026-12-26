// The settings card: a panel of rows, each a label and help text on the left and its control on the right.
import { Children, Fragment, isValidElement, useMemo, type ReactNode } from 'react'
import { CustomSelect, type SelectOption } from '../../components/controls'
import { SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON, TAG, TAG_ACCENT, TAG_WARN } from '../../components/glass'

export function Group({ title, intro, extra, id, children }: { title: string; intro?: ReactNode; extra?: ReactNode; id?: string; children: ReactNode }) {
  const headId = `${id ?? title.toLowerCase().replace(/\W+/g, '-')}-title`
  return (
    <section id={id} aria-labelledby={headId} className="overflow-hidden rounded-xl nimbus-glass">
      <header className="border-b border-white/[0.06] px-4 py-3">
        <div className="flex flex-wrap items-center gap-3">
          <h2 id={headId} className="text-sm font-medium text-pearl">{title}</h2>
          {extra}
        </div>
        {intro && <p className="mt-1 max-w-2xl text-xs leading-relaxed text-muted">{intro}</p>}
      </header>
      <div className="divide-y divide-white/[0.06]">{children}</div>
    </section>
  )
}

/** One setting. `top` aligns the control with the label instead of centering it (for tall controls). */
export function Row({ label, labelId, help, children, top }: { label: ReactNode; labelId?: string; help?: ReactNode; children?: ReactNode; top?: boolean }) {
  return (
    <div className={`flex flex-col gap-3 px-4 py-3 sm:flex-row sm:justify-between sm:gap-6 ${top ? 'sm:items-start' : 'sm:items-center'}`}>
      <div className="min-w-0 sm:max-w-md">
        <h3 id={labelId} className="text-[13px] font-medium text-pearl">{label}</h3>
        {help && <div className="mt-0.5 text-xs leading-relaxed text-muted">{help}</div>}
      </div>
      {children && <div className="flex flex-none flex-wrap items-center gap-2 sm:max-w-[60%] sm:justify-end">{children}</div>}
    </div>
  )
}

function textOf(node: ReactNode): string {
  if (typeof node === 'string' || typeof node === 'number') return String(node)
  if (Array.isArray(node)) return node.map(textOf).join('')
  return ''
}

function extractOptions(children: ReactNode): SelectOption[] {
  const out: SelectOption[] = []
  Children.forEach(children, (child) => {
    if (!isValidElement(child)) return
    if (child.type === Fragment) {
      out.push(...extractOptions((child.props as { children?: ReactNode }).children))
      return
    }
    if (child.type === 'option') {
      const props = child.props as { value?: string | number; disabled?: boolean; children?: ReactNode }
      const label = textOf(props.children)
      const value = props.value !== undefined ? String(props.value) : label
      out.push({ value, label, disabled: props.disabled })
    }
  })
  return out
}

export interface SettingsSelectProps {
  value?: string | number
  onChange?: (e: { target: { value: string } }) => void
  options?: readonly SelectOption[]
  onValueChange?: (value: string) => void
  children?: ReactNode
  className?: string
  id?: string
  disabled?: boolean
  'aria-label'?: string
  'aria-labelledby'?: string
}

/** Dark custom dropdown backed by `CustomSelect` so WebKitGTK/Linux never draws an unreadable light GTK popup. */
export function Select({
  value = '',
  onChange,
  options,
  onValueChange,
  children,
  className = '',
  id,
  disabled,
  'aria-label': ariaLabel,
  'aria-labelledby': ariaLabelledBy,
}: SettingsSelectProps) {
  const resolved = useMemo(() => options ?? extractOptions(children), [options, children])
  return (
    <span className="inline-flex max-w-[18rem] items-center">
      <CustomSelect
        id={id}
        options={resolved}
        value={String(value)}
        disabled={disabled}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        className={className}
        onChange={(next) => {
          onValueChange?.(next)
          onChange?.({ target: { value: next } })
        }}
      />
    </span>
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
        <button key={o.label} type="button" data-nav aria-pressed={value === o.v} onClick={() => onChange(o.v)} className={`${SEGMENT} ${value === o.v ? SEGMENT_ON : SEGMENT_IDLE}`}>
          {o.label}
        </button>
      ))}
    </div>
  )
}

export { TAG, TAG_ACCENT, TAG_WARN }
export const BTN_DANGER_SM =
  'inline-flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap h-8 rounded-lg bg-danger px-3 text-[13px] font-medium text-canvas transition-colors hover:bg-danger/90 nimbus-focus disabled:cursor-not-allowed disabled:opacity-50'
export const BTN_DANGER_GLASS_SM =
  'inline-flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap h-8 rounded-lg border border-danger/40 bg-danger/10 px-3 text-[13px] font-medium text-danger transition-colors hover:bg-danger/20 nimbus-focus disabled:cursor-not-allowed disabled:opacity-50'
export const KBD = 'inline-flex items-center justify-center rounded-md border border-white/15 bg-white/[0.07] px-1.5 py-0.5 font-mono text-[11px] font-medium leading-none text-mist shadow-[inset_0_-1px_0_rgba(0,0,0,0.35)]'
