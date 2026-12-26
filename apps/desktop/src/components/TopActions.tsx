import { memo } from 'react'
import { useNavigate } from 'react-router-dom'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import { useKiosk } from '../app/kiosk'
import { KioskStatusBadge } from './KioskStatusBadge'

const ARROW =
  'flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-muted transition-colors hover:bg-white/[0.08] hover:text-pearl nimbus-focus'

/**
 * The window's title bar: back / forward (the desktop window has no browser buttons) and system status badges.
 * It stays put while the page scrolls under it. With `overlay` the artwork starts right below it, so it draws no line
 * of its own.
 */
export const TopActions = memo(function TopActions({ overlay }: { overlay: boolean }) {
  const nav = useNavigate()
  const kiosk = useKiosk()

  return (
    // The empty space between the buttons moves the window (Windows, where the app draws its own frame); right padding
    // keeps status controls clear of the window buttons in the corner.
    <div
      data-tauri-drag-region
      className={`relative z-30 flex h-10 flex-none items-center justify-between gap-4 border-b bg-well px-3 ${
        kiosk.enabled ? '' : 'in-data-[platform=windows]:pr-[150px]!'
      } ${overlay ? 'border-transparent' : 'border-white/[0.08]'}`}
    >
      <div className="flex items-center gap-0.5">
        <button type="button" className={ARROW} onClick={() => nav(-1)} aria-label="Back" title="Back">
          <ChevronLeft className="h-4 w-4" aria-hidden="true" />
        </button>
        <button type="button" className={ARROW} onClick={() => nav(1)} aria-label="Forward" title="Forward">
          <ChevronRight className="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
      <div className="flex items-center">
        <KioskStatusBadge />
      </div>
    </div>
  )
})
