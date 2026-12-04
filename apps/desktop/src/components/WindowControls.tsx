// Windows only: the window has no system frame (tauri.windows.conf.json), so the app draws its own minimize, maximize
// and close buttons and a strip to drag the window by. Elsewhere the system title bar stays and this draws nothing.
import { useEffect, useState } from 'react'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { Copy, Minus, Square, X } from 'lucide-react'
import { inTauri } from '../services/api'

export const customFrame =
  (inTauri && typeof navigator !== 'undefined' && /Windows/.test(navigator.userAgent)) ||
  // In the browser preview, `localStorage['nimbus.frame'] = '1'` draws the controls (inert) to check the layout.
  (import.meta.env.DEV && !inTauri && typeof localStorage !== 'undefined' && localStorage.getItem('nimbus.frame') === '1')

/** The window, or nothing in the browser preview. */
const current = () => (inTauri ? getCurrentWindow() : null)

const BTN =
  'flex h-8 w-10 cursor-pointer items-center justify-center rounded-lg text-mist transition-colors hover:bg-white/15 hover:text-pearl nimbus-focus'

/** Minimize, maximize/restore and close, as a glass cluster that matches the top actions. */
export function WindowControls({ className = '' }: { className?: string }) {
  const [maximized, setMaximized] = useState(false)
  useEffect(() => {
    const win = current()
    if (!customFrame || !win) return
    let live = true
    let off: (() => void) | undefined
    const read = () => win.isMaximized().then((m) => live && setMaximized(m), () => {})
    read()
    win.onResized(read).then((u) => (live ? (off = u) : u()), () => {})
    return () => {
      live = false
      off?.()
    }
  }, [])
  if (!customFrame) return null
  const win = current()
  return (
    <div role="group" aria-label="Window" className={`flex items-center gap-0.5 rounded-xl p-1 nimbus-glass-elevated shadow-lg ${className}`}>
      <button type="button" className={BTN} onClick={() => void win?.minimize()} aria-label="Minimize" title="Minimize">
        <Minus className="h-4 w-4" aria-hidden="true" />
      </button>
      <button type="button" className={BTN} onClick={() => void win?.toggleMaximize()} aria-label={maximized ? 'Restore' : 'Maximize'} title={maximized ? 'Restore' : 'Maximize'}>
        {maximized ? <Copy className="h-3.5 w-3.5 -scale-x-100" aria-hidden="true" /> : <Square className="h-3.5 w-3.5" aria-hidden="true" />}
      </button>
      <button
        type="button"
        className={`${BTN} hover:!bg-red-500/80 hover:!text-white`}
        onClick={() => void win?.close()}
        aria-label="Close"
        title="Close"
      >
        <X className="h-4 w-4" aria-hidden="true" />
      </button>
    </div>
  )
}

/**
 * The window's frame in the app shell: a thin drag strip along the top edge (double-click maximizes, as with a title
 * bar) and the controls pinned top-right, above every page and dialog so the window can always be closed.
 */
export function WindowFrame() {
  if (!customFrame) return null
  return (
    <>
      {/* Not over the video player, which draws the controls in its own header. */}
      <div data-tauri-drag-region aria-hidden="true" className="fixed inset-x-0 top-0 z-[390] h-3 in-[.video-mode]:hidden" />
      <WindowControls className="fixed right-4 top-8 z-[400] in-[.video-mode]:hidden" />
    </>
  )
}
