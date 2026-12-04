import { memo } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { ChevronLeft, ChevronRight, Search } from 'lucide-react'
import { openPalette } from './CommandPalette'

const PILL = 'inline-flex items-center rounded-xl nimbus-glass-elevated shadow-lg'
const ARROW =
  'flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.08] hover:text-pearl nimbus-focus'

/**
 * Back / forward (the desktop window has no browser buttons) and the design's "Search · Ctrl+K" trigger, which opens
 * the command palette. It is the first thing in the scrolling page: on pages whose artwork runs to the top (Home's
 * hero, titles) it floats over the art and scrolls away with it, as in the design; elsewhere it is a bar above the
 * content.
 */
export const TopActions = memo(function TopActions({ overlay }: { overlay: boolean }) {
  const nav = useNavigate()
  const loc = useLocation()
  const [params] = useSearchParams()
  const query = loc.pathname === '/search' ? params.get('q') ?? '' : ''

  return (
    // The empty space between the buttons moves the window (Windows, where the app draws its own frame); the search
    // pill keeps clear of the window buttons pinned top-right.
    <div
      data-tauri-drag-region
      className={`z-30 flex items-center justify-between gap-4 in-data-[platform=windows]:pr-[136px]! ${
        overlay ? 'absolute left-5 right-5 top-4 px-4 pt-4 sm:px-6 lg:right-10' : 'relative mb-4'
      }`}
    >
      <div className={`${PILL} gap-0.5 p-1`}>
        <button type="button" className={ARROW} onClick={() => nav(-1)} aria-label="Back">
          <ChevronLeft className="h-4 w-4" aria-hidden="true" />
        </button>
        <button type="button" className={ARROW} onClick={() => nav(1)} aria-label="Forward">
          <ChevronRight className="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
      <button
        type="button"
        onClick={openPalette}
        aria-haspopup="dialog"
        aria-keyshortcuts="Control+K"
        aria-label={query ? `Search: ${query}` : 'Search movies, series, settings and actions'}
        className={`${PILL} cursor-pointer gap-3 px-3.5 py-2 text-xs text-mist transition-colors hover:border-celeste/50 hover:text-pearl nimbus-focus`}
      >
        <Search className="h-3.5 w-3.5 text-muted" aria-hidden="true" />
        <span className="max-w-[260px] truncate">{query || 'Search'}</span>
        <kbd className="rounded border border-white/10 bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px] text-pearl">Ctrl+K</kbd>
      </button>
    </div>
  )
})
