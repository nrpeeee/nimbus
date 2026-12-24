import { memo } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { ChevronLeft, ChevronRight, Search } from 'lucide-react'
import { useKiosk } from '../app/kiosk'
import { openPalette } from './CommandPalette'
import { KioskStatusBadge } from './KioskStatusBadge'

const ARROW =
  'flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-muted transition-colors hover:bg-white/[0.08] hover:text-pearl nimbus-focus'

/**
 * The window's title bar: back / forward (the desktop window has no browser buttons) and the "Search · Ctrl+K"
 * trigger, which opens the command palette. It stays put while the page scrolls under it. With `overlay` the artwork
 * starts right below it, so it draws no line of its own.
 */
export const TopActions = memo(function TopActions({ overlay }: { overlay: boolean }) {
  const nav = useNavigate()
  const loc = useLocation()
  const [params] = useSearchParams()
  const kiosk = useKiosk()
  const query = loc.pathname === '/search' ? params.get('q') ?? '' : ''

  return (
    // The empty space between the buttons moves the window (Windows, where the app draws its own frame); the padding
    // on both sides keeps the search box centered and clear of the window buttons in the corner.
    <div
      data-tauri-drag-region
      className={`relative z-30 grid h-10 flex-none grid-cols-[1fr_minmax(0,380px)_1fr] items-center gap-4 border-b bg-well px-3 ${
        kiosk.enabled ? '' : 'in-data-[platform=windows]:pr-[150px]!'
      } ${overlay ? 'border-transparent' : 'border-white/[0.08]'}`}
    >
      <div className="flex items-center gap-0.5 justify-self-start">
        <button type="button" className={ARROW} onClick={() => nav(-1)} aria-label="Back" title="Back">
          <ChevronLeft className="h-4 w-4" aria-hidden="true" />
        </button>
        <button type="button" className={ARROW} onClick={() => nav(1)} aria-label="Forward" title="Forward">
          <ChevronRight className="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
      <button
        type="button"
        onClick={openPalette}
        aria-haspopup="dialog"
        aria-keyshortcuts="Control+K"
        aria-label={query ? `Search: ${query}` : 'Search movies, series, settings and actions'}
        className="flex h-7 w-full cursor-pointer items-center gap-2 rounded-md border border-white/[0.08] bg-canvas px-2 text-xs text-muted transition-colors hover:border-white/15 hover:text-pearl nimbus-focus"
      >
        <Search className="h-4 w-4 flex-none" aria-hidden="true" />
        <span className="min-w-0 flex-1 truncate text-left">{query || 'Search'}</span>
        <kbd className="flex-none font-mono text-[11px] text-muted">Ctrl+K</kbd>
      </button>
      <div className="flex items-center justify-self-end">
        <KioskStatusBadge />
      </div>
    </div>
  )
})
