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

function stepUiScale(dir: 1 | -1) {
  const i = UI_SCALES.indexOf(getUiScale() as (typeof UI_SCALES)[number])
  const next = UI_SCALES[Math.min(UI_SCALES.length - 1, Math.max(0, (i < 0 ? 1 : i) + dir))]
  if (next !== undefined) setUiScale(next)
}

export function onUiScale(l: (s: number) => void) {
  listeners.add(l)
  return () => listeners.delete(l)
}

/** Apply the saved size and listen for Ctrl + / Ctrl − / Ctrl 0, as in a browser. */
let stopKeys: (() => void) | null = null

export function initUiScale(): () => void {
  stopKeys?.()
  const saved = getUiScale()
  if (saved !== 1) void apply(saved)
  const onKey = (e: KeyboardEvent) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return
    if (e.key === '=' || e.key === '+' || e.code === 'NumpadAdd') stepUiScale(1)
    else if (e.key === '-' || e.key === '_' || e.code === 'NumpadSubtract') stepUiScale(-1)
    else if (e.key === '0' || e.code === 'Numpad0') setUiScale(1)
    else return
    e.preventDefault()
  }
  window.addEventListener('keydown', onKey)
  stopKeys = () => {
    window.removeEventListener('keydown', onKey)
    stopKeys = null
  }
  return stopKeys
}
