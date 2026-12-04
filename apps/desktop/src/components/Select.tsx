import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react'
import { createPortal } from 'react-dom'
import * as Icon from './Icons'

export interface SelectOption {
  value: string
  label: string
}

/**
 * A dropdown that replaces the native `<select>`: a button showing the chosen label, and a dark listbox menu under it
 * (above it when there is no room below). The menu is drawn in a portal with fixed positioning, so panels with
 * `overflow: hidden`, sticky headers and drawers never clip it.
 *
 * Keyboard: Enter, Space or the arrow keys open it; arrows, Home and End move; typing jumps to a label; Enter or Space
 * picks; Escape or Tab closes. Focus returns to the button.
 */
export function Select({
  value,
  options,
  onChange,
  id,
  ariaLabel,
  className = '',
  placeholder,
}: {
  value: string
  options: SelectOption[]
  onChange: (value: string) => void
  id?: string
  /** Needed when no `<label htmlFor={id}>` names the control. */
  ariaLabel?: string
  className?: string
  /** Shown when `value` matches no option. */
  placeholder?: string
}) {
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)
  const [pos, setPos] = useState<{ left: number; width: number; top?: number; bottom?: number; maxHeight: number } | null>(null)
  const button = useRef<HTMLButtonElement>(null)
  const list = useRef<HTMLUListElement>(null)
  const listId = useId()
  const typed = useRef({ text: '', at: 0 })

  const selectedIndex = options.findIndex((o) => o.value === value)
  const selected = selectedIndex >= 0 ? options[selectedIndex] : undefined

  const place = useCallback(() => {
    const b = button.current?.getBoundingClientRect()
    if (!b) return
    const gap = 6
    const margin = 12
    const below = window.innerHeight - b.bottom - gap - margin
    const above = b.top - gap - margin
    const wanted = Math.min(320, options.length * 36 + 12)
    const width = Math.max(b.width, 180)
    const left = Math.min(b.left, window.innerWidth - width - margin)
    if (below >= Math.min(wanted, 200) || below >= above) setPos({ left, width, top: b.bottom + gap, maxHeight: Math.max(120, below) })
    else setPos({ left, width, bottom: window.innerHeight - b.top + gap, maxHeight: Math.max(120, above) })
  }, [options.length])

  const openMenu = (at = selectedIndex >= 0 ? selectedIndex : 0) => {
    setActive(at)
    place()
    setOpen(true)
  }
  const close = (refocus = true) => {
    setOpen(false)
    if (refocus) button.current?.focus()
  }
  const pick = (i: number) => {
    const o = options[i]
    if (o && o.value !== value) onChange(o.value)
    close()
  }

  // Follow the button while open (window resize, page scroll); close if it scrolls out of view.
  useLayoutEffect(() => {
    if (!open) return
    place()
    const onMove = () => {
      const b = button.current?.getBoundingClientRect()
      if (!b || b.bottom < 0 || b.top > window.innerHeight) setOpen(false)
      else place()
    }
    window.addEventListener('resize', onMove)
    window.addEventListener('scroll', onMove, true)
    return () => {
      window.removeEventListener('resize', onMove)
      window.removeEventListener('scroll', onMove, true)
    }
  }, [open, place])

  // A click anywhere else closes it without stealing focus back.
  useEffect(() => {
    if (!open) return
    const down = (e: MouseEvent) => {
      const t = e.target as Node
      if (!button.current?.contains(t) && !list.current?.contains(t)) setOpen(false)
    }
    document.addEventListener('mousedown', down)
    return () => document.removeEventListener('mousedown', down)
  }, [open])

  // Keep the highlighted option in view.
  useEffect(() => {
    if (!open) return
    list.current?.querySelector<HTMLElement>(`[data-i="${active}"]`)?.scrollIntoView({ block: 'nearest' })
  }, [open, active])

  const typeahead = (key: string) => {
    const now = performance.now()
    const t = typed.current
    t.text = now - t.at > 700 ? key : t.text + key
    t.at = now
    const q = t.text.toLowerCase()
    const start = open ? active + (t.text.length === 1 ? 1 : 0) : 0
    for (let k = 0; k < options.length; k++) {
      const i = (start + k) % options.length
      if (options[i]!.label.toLowerCase().startsWith(q)) return i
    }
    return -1
  }

  const onKey = (e: ReactKeyboardEvent) => {
    const last = options.length - 1
    if (!open) {
      if (['Enter', ' ', 'ArrowDown', 'ArrowUp'].includes(e.key)) {
        e.preventDefault()
        openMenu()
      } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
        const i = typeahead(e.key)
        if (i >= 0) openMenu(i)
      }
      return
    }
    switch (e.key) {
      case 'ArrowDown': e.preventDefault(); setActive((a) => Math.min(last, a + 1)); break
      case 'ArrowUp': e.preventDefault(); setActive((a) => Math.max(0, a - 1)); break
      case 'Home': e.preventDefault(); setActive(0); break
      case 'End': e.preventDefault(); setActive(last); break
      case 'Enter':
      case ' ': e.preventDefault(); pick(active); break
      case 'Escape': e.preventDefault(); e.stopPropagation(); close(); break
      case 'Tab': setOpen(false); break
      default:
        if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
          const i = typeahead(e.key)
          if (i >= 0) setActive(i)
        }
    }
  }

  return (
    <>
      <button
        ref={button}
        id={id}
        type="button"
        className={`select${open ? ' open' : ''} ${className}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-activedescendant={open ? `${listId}-${active}` : undefined}
        aria-label={ariaLabel}
        onClick={() => (open ? close(false) : openMenu())}
        onKeyDown={onKey}
      >
        <span className="select-value">{selected?.label ?? placeholder ?? ''}</span>
        <Icon.ChevronDown className="select-caret" />
      </button>
      {open && pos &&
        createPortal(
          <ul
            ref={list}
            id={listId}
            role="listbox"
            aria-label={ariaLabel}
            className="select-menu"
            style={{ left: pos.left, minWidth: pos.width, top: pos.top, bottom: pos.bottom, maxHeight: pos.maxHeight }}
          >
            {options.map((o, i) => (
              <li
                key={o.value}
                id={`${listId}-${i}`}
                data-i={i}
                role="option"
                aria-selected={o.value === value}
                className={`select-opt${i === active ? ' active' : ''}${o.value === value ? ' on' : ''}`}
                onMouseEnter={() => setActive(i)}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => pick(i)}
              >
                <span className="select-opt-label">{o.label}</span>
                {o.value === value && <Icon.Check />}
              </li>
            ))}
          </ul>,
          document.body,
        )}
    </>
  )
}
