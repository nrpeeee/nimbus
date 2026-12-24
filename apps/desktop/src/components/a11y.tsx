import { useEffect, type KeyboardEvent, type ReactNode, type RefObject } from 'react'

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]):not([hidden]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'

/** On screen and not switched off, by itself or by a parent (`fieldset disabled`, `inert`). */
const usable = (n: HTMLElement) => n.offsetParent !== null && !n.matches(':disabled') && !n.closest('[inert]')

/**
 * Keeps keyboard focus inside a dialog while it is open and hands it back to whatever had it before
 * (usually the button that opened the dialog) when it closes. The first control (or `initialFocus`
 * match, when given) is focused on open unless something inside has already taken focus. Yields if
 * a newer `[data-overlay]` dialog is open above `root`. Escape is left to the caller.
 */
export function useFocusTrap(root: RefObject<HTMLElement | null>, initialFocus?: string) {
  useEffect(() => {
    const el = root.current
    if (!el) return
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null
    if (!el.contains(document.activeElement)) {
      const preferred = initialFocus ? el.querySelector<HTMLElement>(initialFocus) : null
      const first = (preferred && usable(preferred) ? preferred : null) ?? el.querySelector<HTMLElement>(FOCUSABLE)
      if (first) first.focus({ preventScroll: true })
      else {
        el.tabIndex = -1
        el.focus({ preventScroll: true })
      }
    }
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== 'Tab') return
      // Another modal overlay is open on top of this dialog (for example ReportDialog over InfoPanel): let it own Tab.
      const overlays = Array.from(document.querySelectorAll<HTMLElement>('[data-overlay]'))
      const topOverlay = overlays[overlays.length - 1]
      if (topOverlay && !topOverlay.contains(el) && !el.contains(topOverlay)) return
      const items = Array.from(el.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(usable)
      if (items.length === 0) return e.preventDefault()
      const first = items[0]
      const last = items[items.length - 1]
      if (!first || !last) return
      const active = document.activeElement
      if (e.shiftKey && (active === first || !el.contains(active))) {
        e.preventDefault()
        last.focus()
      } else if (!e.shiftKey && (active === last || !el.contains(active))) {
        e.preventDefault()
        first.focus()
      }
    }
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('keydown', onKey)
      if (previous && document.contains(previous)) previous.focus({ preventScroll: true })
    }
  }, [root, initialFocus])
}

/**
 * Arrow / Home / End move between the tabs of a tab list, and the focused tab becomes the selected one. A list marked
 * `aria-orientation="vertical"` uses up and down, the others left and right.
 */
export function onTabKeys(e: KeyboardEvent<HTMLElement>) {
  const vertical = e.currentTarget.getAttribute('aria-orientation') === 'vertical'
  const forward = vertical ? 'ArrowDown' : 'ArrowRight'
  const keys = [vertical ? 'ArrowUp' : 'ArrowLeft', forward, 'Home', 'End']
  if (!keys.includes(e.key)) return
  const tabs = Array.from(e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')).filter(
    (t) => !t.matches(':disabled') && t.getAttribute('aria-disabled') !== 'true',
  )
  const at = tabs.indexOf(document.activeElement as HTMLElement)
  if (at < 0) return
  e.preventDefault()
  const next =
    e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1 : (at + (e.key === forward ? 1 : -1) + tabs.length) % tabs.length
  tabs[next]?.focus()
  tabs[next]?.click()
}

/** The first thing Tab reaches: jumps past the sidebar to the page itself. */
export function SkipLink({ target }: { target: string }): ReactNode {
  return (
    <a
      className="fixed left-2 top-2 z-[1000] -translate-y-[200%] rounded-lg bg-accent px-3 py-2 text-sm font-medium text-canvas focus:translate-y-0"
      href={`#${target}`}
      onClick={(e) => {
        // The app routes on the URL hash, so move focus by hand instead of letting the link change the route.
        e.preventDefault()
        document.getElementById(target)?.focus()
      }}
    >
      Skip to content
    </a>
  )
}
