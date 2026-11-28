import { inTauri } from './api'

/**
 * Interface size: zooms the whole app (text, controls, artwork) like browser zoom, so the layout reflows (the sidebar
 * collapses to icons when the zoomed window gets narrow) instead of overflowing. Up to 200% (WCAG 1.4.4). Kept on this
 * device only, because it describes this screen and how far away people sit from it.
 */
export const UI_SCALES = [0.9, 1, 1.1, 1.25, 1.5, 1.75, 2] as const
const KEY = 'nimbus.uiScale'
const listeners = new Set<(s: number) => void>()

export function getUiScale(): number {
  try {
    const v = Number(localStorage.getItem(KEY))
    return UI_SCALES.includes(v as (typeof UI_SCALES)[number]) ? v : 1
  } catch {
    return 1
  }
}

async function apply(scale: number) {
  if (inTauri) {
    try {
      const { getCurrentWebview } = await import('@tauri-apps/api/webview')
      await getCurrentWebview().setZoom(scale)
      return
    } catch {
      // fall through to CSS zoom if the webview can't zoom
    }
  }
  document.documentElement.style.setProperty('zoom', scale === 1 ? '' : String(scale))
}

export function setUiScale(scale: number) {
  const s = UI_SCALES.reduce((best, x) => (Math.abs(x - scale) < Math.abs(best - scale) ? x : best), 1)
  try {
    localStorage.setItem(KEY, String(s))
  } catch {
    // storage unavailable: the size still applies for this session
  }
  void apply(s)
  listeners.forEach((l) => l(s))
}

export function stepUiScale(dir: 1 | -1) {
  const i = UI_SCALES.indexOf(getUiScale() as (typeof UI_SCALES)[number])
  setUiScale(UI_SCALES[Math.min(UI_SCALES.length - 1, Math.max(0, (i < 0 ? 1 : i) + dir))])
}

export function onUiScale(l: (s: number) => void) {
  listeners.add(l)
  return () => listeners.delete(l)
}

/** Apply the saved size and listen for Ctrl + / Ctrl − / Ctrl 0, as in a browser. */
export function initUiScale() {
  const saved = getUiScale()
  if (saved !== 1) void apply(saved)
  window.addEventListener('keydown', (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return
    if (e.key === '=' || e.key === '+') stepUiScale(1)
    else if (e.key === '-' || e.key === '_') stepUiScale(-1)
    else if (e.key === '0') setUiScale(1)
    else return
    e.preventDefault()
  })
}
