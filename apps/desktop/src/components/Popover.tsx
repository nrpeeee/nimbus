import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { useLocation } from 'react-router-dom'

/**
 * A button that opens a rounded glass panel under it. Closes on Escape, on a click outside, and when something inside
 * calls `close`; focus returns to the button. The panel is a plain region (not modal): Tab moves through it and on.
 */
export function Popover({
  label,
  trigger,
  triggerClass = 'icon-btn round glass',
  align = 'end',
  className = '',
  badge,
  children,
}: {
  /** What the button and panel are called for screen readers. */
  label: string
  trigger: ReactNode
  triggerClass?: string
  align?: 'start' | 'end'
  className?: string
  badge?: number
  children: (close: () => void) => ReactNode
}) {
  const [open, setOpen] = useState(false)
  const wrap = useRef<HTMLDivElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  const id = useId()
  // Going to another page closes it (the top bar, and its pop-ups, stay mounted across pages).
  const loc = useLocation()
  useEffect(() => setOpen(false), [loc.pathname, loc.search])
  const close = (refocus = true) => {
    setOpen(false)
    if (refocus) button.current?.focus()
  }
  useEffect(() => {
    if (!open) return
    const down = (e: MouseEvent) => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false)
    }
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      e.stopPropagation()
      close()
    }
    document.addEventListener('mousedown', down)
    document.addEventListener('keydown', key, true)
    return () => {
      document.removeEventListener('mousedown', down)
      document.removeEventListener('keydown', key, true)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open])
  return (
    <div ref={wrap} className="pop-wrap">
      <button
        ref={button}
        type="button"
        className={`${triggerClass}${open ? ' open' : ''}`}
        aria-label={label}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        title={label}
        onClick={() => setOpen((o) => !o)}
      >
        {trigger}
        {!!badge && <span className="badge" aria-hidden="true">{badge > 9 ? '9+' : badge}</span>}
      </button>
      {open && (
        <div id={id} className={`pop ${align} ${className}`} role="region" aria-label={label}>
          {children(() => close())}
        </div>
      )}
    </div>
  )
}
