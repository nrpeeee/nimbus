import { useEffect, useId, useLayoutEffect, useRef, useState, type InputHTMLAttributes, type KeyboardEvent, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { Check, ChevronDown, Search } from 'lucide-react'
import { SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON } from './glass'

const useIsomorphicLayoutEffect = typeof window !== 'undefined' ? useLayoutEffect : useEffect

export interface SelectOption {
  value: string
  label: string
  disabled?: boolean
}

export interface PopoverLayout {
  placement: 'bottom' | 'top'
  top?: number
  bottom?: number
  left?: number
  right?: number
  minWidth: number
  maxWidth: number
  maxHeight: number
}

/**
 * Compute fixed viewport coordinates for a dropdown popover, flipping upward when there is not enough room below and
 * right-aligning when the trigger sits near the right edge of the window.
 */
export function computePopoverPosition(
  rect: { top: number; bottom: number; left: number; right: number; width: number },
  viewport: { width: number; height: number },
  optionCount: number,
): PopoverLayout {
  const GAP = 4
  const MARGIN = 8
  const MAX_MENU_H = 280
  const ROW_H = 34
  const estimatedH = Math.min(MAX_MENU_H, Math.max(ROW_H + 8, optionCount * ROW_H + 8))

  const spaceBelow = Math.max(0, viewport.height - rect.bottom - MARGIN - GAP)
  const spaceAbove = Math.max(0, rect.top - MARGIN - GAP)
  const openUp = spaceBelow < estimatedH && spaceAbove > spaceBelow
  const maxHeight = Math.max(96, Math.min(MAX_MENU_H, openUp ? spaceAbove : spaceBelow))

  const safeViewportW = Math.max(120, viewport.width - MARGIN * 2)
  const minWidth = Math.min(Math.max(rect.width, 160), safeViewportW)
  const preferredMaxW = Math.min(Math.max(rect.width, 360), safeViewportW)

  const fitsLeft = rect.left + preferredMaxW <= viewport.width - MARGIN
  const alignRight = !fitsLeft && rect.right - MARGIN >= minWidth

  const horiz = alignRight
    ? {
        right: Math.max(MARGIN, viewport.width - rect.right),
        maxWidth: Math.min(preferredMaxW, Math.max(minWidth, rect.right - MARGIN)),
      }
    : {
        left: Math.max(MARGIN, Math.min(rect.left, viewport.width - MARGIN - minWidth)),
        maxWidth: Math.min(preferredMaxW, Math.max(minWidth, viewport.width - MARGIN - Math.max(MARGIN, rect.left))),
      }

  return openUp
    ? {
        placement: 'top',
        bottom: Math.max(MARGIN, viewport.height - rect.top + GAP),
        minWidth,
        maxHeight,
        ...horiz,
      }
    : {
        placement: 'bottom',
        top: Math.max(MARGIN, rect.bottom + GAP),
        minWidth,
        maxHeight,
        ...horiz,
      }
}

/** Find the next non-disabled option index moving by `delta` (+1 or -1), or -1 if none exists. */
export function nextEnabledOptionIndex(
  options: readonly SelectOption[],
  fromIndex: number,
  delta: 1 | -1,
): number {
  if (options.length === 0) return -1
  let i = fromIndex + delta
  while (i >= 0 && i < options.length) {
    if (!options[i]?.disabled) return i
    i += delta
  }
  return fromIndex >= 0 && fromIndex < options.length && !options[fromIndex]?.disabled ? fromIndex : -1
}

function edgeEnabledIndex(options: readonly SelectOption[], fromEnd: boolean): number {
  if (fromEnd) {
    for (let i = options.length - 1; i >= 0; i--) if (!options[i]?.disabled) return i
    return -1
  }
  for (let i = 0; i < options.length; i++) if (!options[i]?.disabled) return i
  return -1
}

export interface CustomSelectProps {
  options: readonly SelectOption[]
  value: string
  onChange: (value: string) => void
  id?: string
  disabled?: boolean
  placeholder?: string
  'aria-label'?: string
  'aria-labelledby'?: string
  className?: string
  /** Initial open state (useful for unit tests inspecting listbox markup). */
  defaultOpen?: boolean
}

/**
 * Zero-dependency dark-styled dropdown replacing native `<select>` so Linux (WebKitGTK), Windows and macOS all draw
 * consistent, high-contrast popovers.
 */
export function CustomSelect({
  options,
  value,
  onChange,
  id,
  disabled = false,
  placeholder = '',
  'aria-label': ariaLabel,
  'aria-labelledby': ariaLabelledBy,
  className = '',
  defaultOpen = false,
}: CustomSelectProps) {
  const uid = useId()
  const listboxId = `${uid}-listbox`
  const optionId = (idx: number) => `${uid}-opt-${idx}`

  const triggerRef = useRef<HTMLButtonElement>(null)
  const menuRef = useRef<HTMLDivElement>(null)

  const [open, setOpen] = useState(defaultOpen && !disabled)
  const [activeIndex, setActiveIndex] = useState(-1)
  const [layout, setLayout] = useState<PopoverLayout | null>(null)

  const selectedIndex = options.findIndex((o) => o.value === value)
  const selectedOption = selectedIndex >= 0 ? options[selectedIndex] : undefined
  const displayLabel = selectedOption?.label ?? placeholder

  // Close immediately if the control becomes disabled.
  useEffect(() => {
    if (disabled && open) setOpen(false)
  }, [disabled, open])

  const updateLayout = () => {
    const el = triggerRef.current
    if (!el || typeof window === 'undefined') return
    const rect = el.getBoundingClientRect()
    // If the trigger scrolled completely out of the viewport, dismiss the floating menu.
    if (rect.bottom < 0 || rect.top > window.innerHeight) {
      setOpen(false)
      return
    }
    setLayout(computePopoverPosition(rect, { width: window.innerWidth, height: window.innerHeight }, options.length))
  }

  useIsomorphicLayoutEffect(() => {
    if (!open) return
    updateLayout()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, options.length])

  useEffect(() => {
    if (!open || typeof document === 'undefined') return
    const onPointerDown = (e: MouseEvent | PointerEvent) => {
      const target = e.target as Node | null
      if (target && (triggerRef.current?.contains(target) || menuRef.current?.contains(target))) return
      setOpen(false)
    }
    const onResize = () => updateLayout()
    const onScroll = (e: Event) => {
      const target = e.target as Node | null
      if (target && menuRef.current?.contains(target)) return
      updateLayout()
    }
    document.addEventListener('pointerdown', onPointerDown, true)
    window.addEventListener('resize', onResize)
    window.addEventListener('scroll', onScroll, true)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown, true)
      window.removeEventListener('resize', onResize)
      window.removeEventListener('scroll', onScroll, true)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, options.length])

  // Keep the keyboard-highlighted option scrolled into view inside tall lists.
  useEffect(() => {
    if (!open || activeIndex < 0) return
    const optEl = menuRef.current?.querySelector<HTMLElement>(`[data-option-index="${activeIndex}"]`)
    optEl?.scrollIntoView({ block: 'nearest' })
  }, [open, activeIndex])

  const openMenu = (initialFromEnd = false) => {
    if (disabled) return
    const start =
      selectedIndex >= 0 && !options[selectedIndex]?.disabled
        ? selectedIndex
        : edgeEnabledIndex(options, initialFromEnd)
    setActiveIndex(start)
    setOpen(true)
  }

  const commit = (idx: number) => {
    const opt = options[idx]
    if (!opt || opt.disabled) return
    setOpen(false)
    if (opt.value !== value) onChange(opt.value)
    triggerRef.current?.focus()
  }

  const onKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return
    if (!open) {
      if (e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowDown') {
        e.preventDefault()
        openMenu(false)
      } else if (e.key === 'ArrowUp') {
        e.preventDefault()
        openMenu(true)
      }
      return
    }

    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault()
        e.stopPropagation()
        setActiveIndex((cur) => (cur < 0 ? edgeEnabledIndex(options, false) : nextEnabledOptionIndex(options, cur, 1)))
        break
      case 'ArrowUp':
        e.preventDefault()
        e.stopPropagation()
        setActiveIndex((cur) => (cur < 0 ? edgeEnabledIndex(options, true) : nextEnabledOptionIndex(options, cur, -1)))
        break
      case 'Home':
        e.preventDefault()
        e.stopPropagation()
        setActiveIndex(edgeEnabledIndex(options, false))
        break
      case 'End':
        e.preventDefault()
        e.stopPropagation()
        setActiveIndex(edgeEnabledIndex(options, true))
        break
      case 'Enter':
      case ' ':
        e.preventDefault()
        e.stopPropagation()
        if (activeIndex >= 0) commit(activeIndex)
        else setOpen(false)
        break
      case 'Escape':
        e.preventDefault()
        e.stopPropagation()
        setOpen(false)
        triggerRef.current?.focus()
        break
      case 'Tab':
        setOpen(false)
        break
    }
  }

  const listbox = open ? (
    <div
      ref={menuRef}
      id={listboxId}
      role="listbox"
      aria-label={ariaLabel}
      aria-labelledby={ariaLabelledBy}
      style={
        layout
          ? {
              position: 'fixed',
              top: layout.top,
              bottom: layout.bottom,
              left: layout.left,
              right: layout.right,
              minWidth: layout.minWidth,
              maxWidth: layout.maxWidth,
              maxHeight: layout.maxHeight,
            }
          : undefined
      }
      className="z-50 overflow-y-auto rounded-lg p-1 nimbus-glass-elevated shadow-[var(--shadow-float)]"
    >
      {options.map((opt, idx) => {
        const isSelected = opt.value === value
        const isActive = idx === activeIndex
        return (
          <div
            key={`${opt.value}-${idx}`}
            id={optionId(idx)}
            role="option"
            data-option-index={idx}
            aria-selected={isSelected}
            aria-disabled={opt.disabled || undefined}
            onMouseDown={(e) => e.preventDefault()}
            onMouseEnter={() => {
              if (!opt.disabled) setActiveIndex(idx)
            }}
            onClick={() => {
              if (!opt.disabled) commit(idx)
            }}
            className={`flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-1.5 text-left text-[13px] transition-colors select-none ${
              opt.disabled
                ? 'cursor-not-allowed text-muted/50'
                : isSelected
                  ? isActive
                    ? 'cursor-pointer bg-white/[0.14] font-medium text-pearl'
                    : 'cursor-pointer bg-white/[0.1] font-medium text-pearl'
                  : isActive
                    ? 'cursor-pointer bg-white/[0.08] text-pearl'
                    : 'cursor-pointer text-mist hover:bg-white/[0.08] hover:text-pearl'
            }`}
          >
            <span className="min-w-0 flex-1 truncate">{opt.label}</span>
            {isSelected && <Check className="h-3.5 w-3.5 flex-none text-accent" aria-hidden="true" />}
          </div>
        )
      })}
    </div>
  ) : null

  return (
    <>
      <button
        ref={triggerRef}
        id={id}
        type="button"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listboxId : undefined}
        aria-activedescendant={open && activeIndex >= 0 ? optionId(activeIndex) : undefined}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        disabled={disabled}
        title={displayLabel || undefined}
        onClick={() => (open ? setOpen(false) : openMenu(false))}
        onKeyDown={onKeyDown}
        className={`inline-flex h-8 w-full cursor-pointer items-center justify-between gap-2 rounded-lg border bg-well pl-3 pr-2.5 text-left text-[13px] transition-colors disabled:cursor-not-allowed disabled:opacity-50 nimbus-focus ${
          open ? 'border-white/25' : 'border-white/10 hover:border-white/20'
        } ${selectedOption ? 'text-pearl' : 'text-muted'} ${className}`}
      >
        <span className="min-w-0 flex-1 truncate">{displayLabel}</span>
        <ChevronDown
          className={`h-3.5 w-3.5 flex-none text-muted transition-transform duration-150 ${open ? 'rotate-180' : ''}`}
          aria-hidden="true"
        />
      </button>
      {listbox && (typeof document !== 'undefined' ? createPortal(listbox, document.body) : listbox)}
    </>
  )
}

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
        data-nav
        checked={checked}
        disabled={disabled}
        aria-label={label}
        onChange={(e) => onChange(e.target.checked)}
        className="peer absolute inset-0 z-10 cursor-pointer opacity-0 disabled:cursor-not-allowed"
      />
      <span
        aria-hidden="true"
        className="relative h-5 w-9 rounded-full bg-white/15 transition-colors peer-checked:bg-accent peer-disabled:opacity-50 peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-accent after:absolute after:left-0.5 after:top-0.5 after:h-4 after:w-4 after:rounded-full after:bg-pearl after:transition-transform peer-checked:after:translate-x-4"
      />
    </span>
  )
}

/** A glass row with a label on the left and a switch on the right; the whole row toggles it. */
export function SwitchRow({ checked, onChange, children }: { checked: boolean; onChange: (v: boolean) => void; children: ReactNode }) {
  return (
    <label className="flex cursor-pointer items-center justify-between gap-4 rounded-lg px-3 py-2 nimbus-glass">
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
        <button key={v} type="button" data-nav aria-pressed={value === v} onClick={() => onChange(v)} className={`${SEGMENT} ${value === v ? SEGMENT_ON : SEGMENT_IDLE}`}>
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
      className={`h-8 rounded-lg bg-well px-3 text-[13px] text-pearl outline-none transition-colors placeholder:text-muted border border-white/10 hover:border-white/20 focus-visible:border-accent/60 focus-visible:ring-2 focus-visible:ring-accent/30 disabled:opacity-50 ${className}`}
    />
  )
}

/** A filter box with the search glyph. */
export function SearchField({ value, onChange, label, placeholder, className = '' }: { value: string; onChange: (v: string) => void; label: string; placeholder?: string; className?: string }) {
  return (
    <div className={`relative ${className}`}>
      <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" aria-hidden="true" />
      <TextField type="search" value={value} onChange={(e) => onChange(e.target.value)} aria-label={label} placeholder={placeholder} className="w-full pl-9" />
    </div>
  )
}

/** Keyboard shortcut badge used across the title bar, command palette, tooltips and settings. */
export function Kbd({ children, className = '' }: { children: ReactNode; className?: string }) {
  return (
    <kbd
      className={`inline-flex items-center justify-center rounded-md border border-white/15 bg-white/[0.07] px-1.5 py-0.5 font-mono text-[11px] font-medium leading-none text-mist shadow-[inset_0_-1px_0_rgba(0,0,0,0.35)] ${className}`}
    >
      {children}
    </kbd>
  )
}
