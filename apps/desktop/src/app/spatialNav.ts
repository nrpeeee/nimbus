import { useEffect } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'

export type Dir = 'left' | 'right' | 'up' | 'down'
export interface Box { left: number; top: number; right: number; bottom: number }

const cx = (b: Box) => (b.left + b.right) / 2
const cy = (b: Box) => (b.top + b.bottom) / 2
/** Gap between two intervals on one axis; 0 when they overlap. */
const gap = (a0: number, a1: number, b0: number, b1: number) => Math.max(0, b0 - a1, a0 - b1)
const overlap = (a0: number, a1: number, b0: number, b1: number) => Math.max(0, Math.min(a1, b1) - Math.max(a0, b0))

/**
 * The item to move to from `from` in direction `dir`, or null if there is none (end of a row, last row...).
 * Left/right stay within the current row: a candidate must share at least a third of the height. Up/down go to the
 * nearest row in that direction and, within it, to the item most in line horizontally, so moving down from a poster
 * lands under it rather than at the start of the next row.
 */
export function pickNext<T>(from: Box, candidates: { box: Box; item: T }[], dir: Dir): T | null {
  const h = from.bottom - from.top
  const w = from.right - from.left
  const scored = candidates
    .map(({ box: b, item }) => {
      if (dir === 'left' || dir === 'right') {
        const ahead = dir === 'right' ? cx(b) - cx(from) > w * 0.3 : cx(from) - cx(b) > w * 0.3
        const sameRow = overlap(from.top, from.bottom, b.top, b.bottom) >= Math.min(h, b.bottom - b.top) / 3
        if (!ahead || !sameRow) return null
        const primary = dir === 'right' ? Math.max(0, b.left - from.right) : Math.max(0, from.left - b.right)
        return { item, primary, ortho: Math.abs(cy(b) - cy(from)) }
      }
      const ahead = dir === 'down' ? cy(b) - cy(from) > h * 0.5 : cy(from) - cy(b) > h * 0.5
      if (!ahead) return null
      const primary = dir === 'down' ? Math.max(0, b.top - from.bottom) : Math.max(0, from.top - b.bottom)
      return { item, primary, ortho: gap(from.left, from.right, b.left, b.right) + Math.abs(cx(b) - cx(from)) * 0.05 }
    })
    .filter((x): x is { item: T; primary: number; ortho: number } => x !== null)
  if (scored.length === 0) return null
  // Only the nearest band (row or column) in that direction competes; inside it, the best-aligned item wins.
  const nearest = Math.min(...scored.map((x) => x.primary))
  const band = scored.filter((x) => x.primary <= nearest + 48)
  band.sort((a, b) => a.ortho - b.ortho || a.primary - b.primary)
  return band[0]?.item ?? null
}

/**
 * Explicit spatial navigation targets marked with `data-nav` across Home, Discover, Details,
 * Library, Settings, NavRail, and Player overlays.
 */
export const NAV_TARGETS = '[data-nav]:not([disabled]):not([aria-disabled="true"])'

const KEYS: Record<string, Dir> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' }

/**
 * True when arrow keys belong to text editing, select dropdowns, or sliders.
 * Switch/checkbox inputs (`type="checkbox"`, `type="radio"`, `type="button"`, `type="submit"`) are NOT text editors
 * and participate in spatial navigation.
 */
export function isEditableTarget(el: Element | null): boolean {
  if (!el) return false
  if (el.closest('textarea, select, [contenteditable="true"], [role="slider"], [role="combobox"]')) return true
  const input = el.closest('input')
  if (!input) return false
  const t = (input.getAttribute('type') ?? 'text').toLowerCase()
  return t !== 'checkbox' && t !== 'radio' && t !== 'button' && t !== 'submit'
}

/** The element with its box, or null when it isn't on screen. Measured once; layout reads are the costly part. */
function measureVisible(el: HTMLElement): { el: HTMLElement; box: Box } | null {
  // A hidden element has an empty box. (`offsetParent` would also rule out every `position: fixed` target.)
  const box = el.getBoundingClientRect()
  return box.width > 0 && box.height > 0 ? { el, box } : null
}

function measureTargets(root: ParentNode): { el: HTMLElement; box: Box }[] {
  return Array.from(root.querySelectorAll<HTMLElement>(NAV_TARGETS))
    .map(measureVisible)
    .filter((x): x is { el: HTMLElement; box: Box } => x !== null)
}

function pickNearestInView(container: HTMLElement, items: { el: HTMLElement; box: Box }[], refY?: number): HTMLElement | null {
  if (items.length === 0) return null
  const view = container.getBoundingClientRect()
  const visible = items.filter(
    ({ box: r }) => r.bottom > view.top && r.top < view.bottom && r.right > view.left && r.left < view.right,
  )
  const pool = visible.length > 0 ? visible : items
  if (refY != null) {
    return pool.slice().sort((a, b) => Math.abs(cy(a.box) - refY) - Math.abs(cy(b.box) - refY) || a.box.left - b.box.left)[0]?.el ?? null
  }
  return pool.slice().sort((a, b) => a.box.top - b.box.top || a.box.left - b.box.left)[0]?.el ?? null
}

/**
 * Resolve the active spatial-navigation container, or null if spatial navigation should yield
 * (e.g. inside CommandPalette / ReportDialog, or on `/player` when no `[data-nav-scope]` overlay is open).
 */
export function resolveNavScope(doc: Document, pathname: string): { scope: HTMLElement; isModal: boolean } | null {
  const overlays = Array.from(doc.querySelectorAll<HTMLElement>('[data-overlay]'))
  if (overlays.length > 0) {
    const topOverlay = overlays[overlays.length - 1]
    if (!topOverlay) return null
    const scoped = topOverlay.matches('[data-nav-scope]')
      ? topOverlay
      : topOverlay.querySelector<HTMLElement>('[data-nav-scope]')
    return scoped ? { scope: scoped, isModal: true } : null
  }

  if (pathname === '/player') {
    const playerScopes = Array.from(doc.querySelectorAll<HTMLElement>('[data-nav-scope]'))
    const topScope = playerScopes[playerScopes.length - 1]
    return topScope ? { scope: topScope, isModal: true } : null
  }

  const content = doc.getElementById('content')
  return content ? { scope: content, isModal: false } : null
}

/**
 * Arrow keys move focus between `[data-nav]` cards, buttons, rows, and controls by where they are on screen,
 * so the app works from a keyboard or a remote on a TV-connected PC; Backspace goes back. Keys are left alone while
 * typing, inside non-scoped dialogs (CommandPalette, ReportDialog), on horizontal tab lists (they have their own
 * arrow keys), and on the player page when no overlay panel is open (arrows seek/adjust volume there).
 */
export function useSpatialNav() {
  const nav = useNavigate()
  const loc = useLocation()
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return
      const active = document.activeElement
      if (isEditableTarget(active)) return

      const resolved = resolveNavScope(document, loc.pathname)
      if (!resolved) return
      const { scope, isModal } = resolved

      if (e.key === 'Backspace' && !e.shiftKey) {
        if (loc.pathname !== '/' && loc.pathname !== '/player') {
          e.preventDefault()
          nav(-1)
        }
        return
      }
      const dir = KEYS[e.key]
      if (!dir || e.shiftKey) return

      const rail = isModal ? null : document.querySelector<HTMLElement>('[data-nav-rail]')
      const current = active instanceof HTMLElement ? active.closest<HTMLElement>(NAV_TARGETS) : null
      const inRail = !!(rail && current && rail.contains(current))

      if (inRail && rail) {
        const railItems = measureTargets(rail)
        const from = current.getBoundingClientRect()
        let target: HTMLElement | null = null
        if (dir === 'up' || dir === 'down') {
          const candidates = railItems.filter(({ el }) => el !== current).map(({ el, box }) => ({ box, item: el }))
          target = pickNext(from, candidates, dir)
        } else if (dir === 'right') {
          const contentItems = measureTargets(scope)
          target = pickNearestInView(scope, contentItems, cy(from))
        }
        if (!target) return
        e.preventDefault()
        target.focus({ preventScroll: true })
        const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
        target.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: reduce ? 'auto' : 'smooth' })
        return
      }

      const measured = measureTargets(scope)
      if (measured.length === 0) return

      let target: HTMLElement | null = null
      if (!current || !scope.contains(current)) {
        // Nothing in the active scope has focus yet: the first arrow press picks the top-left item on screen.
        if (!isModal && active && active !== document.body && active !== scope) return
        target = pickNearestInView(scope, measured)
      } else {
        // Tabs move with left/right themselves (onTabKeys); a vertical list uses up/down, so left/right leave it.
        const vertical = current.closest('[role="tablist"]')?.getAttribute('aria-orientation') === 'vertical'
        if (current.getAttribute('role') === 'tab' && !vertical && (dir === 'left' || dir === 'right')) return
        const from = current.getBoundingClientRect()
        const candidates = measured
          .filter(({ el }) => el !== current && !current.contains(el))
          .map(({ el, box }) => ({ box, item: el }))
        target = pickNext(from, candidates, dir)
        // Pressing Left at the left edge of main content jumps cleanly to the NavRail.
        if (!target && dir === 'left' && rail) {
          const railItems = measureTargets(rail)
          target = pickNearestInView(rail, railItems, cy(from))
        }
      }
      if (!target) return
      e.preventDefault()
      target.focus({ preventScroll: true })
      const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
      target.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: reduce ? 'auto' : 'smooth' })
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [loc.pathname, nav])
}
