// Windows only: the window has no system frame (tauri.windows.conf.json), so the app draws its own minimize, maximize
// and close buttons and a strip to drag the window by. Elsewhere the system title bar stays and this draws nothing.
import { useEffect, useState } from 'react'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { Copy, Minus, Square, X } from 'lucide-react'
import { inTauri } from '../services/api'
import { useKiosk } from '../app/kiosk'

export const customFrame =
  (inTauri && typeof navigator !== 'undefined' && /Windows/.test(navigator.userAgent)) ||
  // In the browser preview, `localStorage['nimbus.frame'] = '1'` draws the controls (inert) to check the layout.
  (import.meta.env.DEV && !inTauri && typeof localStorage !== 'undefined' && localStorage.getItem('nimbus.frame') === '1')

/** The window, or nothing in the browser preview. */
const current = () => (inTauri ? getCurrentWindow() : null)

const BTN =
  'flex h-10 w-[46px] cursor-default items-center justify-center text-mist transition-colors hover:bg-white/10 hover:text-pearl nimbus-focus focus-visible:outline-offset-[-2px]!'

/** Minimize, maximize/restore and close, sized like the system's own so they sit flush in the window's corner. */
export function WindowControls({ className = '' }: { className?: string }) {
  const kiosk = useKiosk()
  const [maximized, setMaximized] = useState(false)
  useEffect(() => {
    const win = current()
    if (!customFrame || kiosk.enabled || !win) return
    let live = true
    let off: (() => void) | undefined
    const read = () => win.isMaximized().then((m) => live && setMaximized(m), () => {})
    read()
    win.onResized(read).then((u) => (live ? (off = u) : u()), () => {})
    return () => {
      live = false
      off?.()
    }
  }, [kiosk.enabled])
  if (!customFrame || kiosk.enabled) return null
  const win = current()
  return (
    <div role="group" aria-label="Window" className={`flex items-center ${className}`}>
      <button type="button" className={BTN} onClick={() => void win?.minimize()} aria-label="Minimize" title="Minimize">
        <Minus className="h-4 w-4" aria-hidden="true" />
      </button>
      <button type="button" className={BTN} onClick={() => void win?.toggleMaximize()} aria-label={maximized ? 'Restore' : 'Maximize'} title={maximized ? 'Restore' : 'Maximize'}>
        {maximized ? <Copy className="h-4 w-4 -scale-x-100" aria-hidden="true" /> : <Square className="h-4 w-4" aria-hidden="true" />}
      </button>
      <button
        type="button"
        className={`${BTN} hover:!bg-[#c42b1c] hover:!text-white`}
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
 * The window's frame in the app shell: a drag strip along the top edge (double-click maximizes, as with a title bar)
 * and the controls in the corner, above every page and dialog so the window can always be moved and closed. The strip
 * stays thin so it doesn't cover the title bar's buttons, and grows to its full height while a dialog hides them.
 */
export function WindowFrame() {
  const kiosk = useKiosk()
  if (!customFrame || kiosk.enabled) return null
  return (
    <>
      {/* Not over the video player, which draws the controls in its own header. */}
      <div data-tauri-drag-region aria-hidden="true" className="fixed inset-x-0 top-0 z-[390] h-1.5 in-[body:has([data-overlay])]:h-10 in-[.video-mode]:hidden" />
      <WindowControls className="fixed right-0 top-0 z-[400] in-[.video-mode]:hidden" />
    </>
  )
}
