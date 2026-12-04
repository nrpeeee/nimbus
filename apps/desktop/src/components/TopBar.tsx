import { memo, useEffect, useState, type ReactNode } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { ChevronLeft, ChevronRight, Maximize2, Minimize2, Search } from 'lucide-react'
import { api } from '../services/api'
import { BROWSE_ROUTES } from '../app/selection'
import { openPalette } from './CommandPalette'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent'
const SURFACE = 'border-hairline-strong bg-canvas/50 text-ink-2 hover:bg-ink/10 hover:text-ink'
/** Class for the round-cornered square buttons on the right (the bell and the account menu use it as their trigger). */
export const TOPBAR_BTN = `relative flex h-9 w-9 items-center justify-center rounded-lg border backdrop-blur-xl transition-colors ${SURFACE} ${FOCUS}`
export const TOPBAR_ACCOUNT = `flex items-center gap-1.5 rounded-lg border py-0.5 pl-0.5 pr-2 backdrop-blur-xl transition-colors ${SURFACE} ${FOCUS}`

const isMac = /Mac|iPhone|iPad/.test(navigator.platform)

/** Back and forward, a search box that also takes a pasted add-on address, and the bell / fullscreen / account on the right. */
export const TopBar = memo(function TopBar({ bell, account }: { bell: ReactNode; account: ReactNode }) {
  const loc = useLocation()
  const nav = useNavigate()
  const [full, setFull] = useState(false)
  // Clear over artwork; frosted once the page has scrolled under it.
  const [scrolled, setScrolled] = useState(false)
  useEffect(() => {
    setScrolled(false)
    const el = document.getElementById('content')
    if (!el) return
    const h = () => setScrolled(el.scrollTop > 24)
    el.addEventListener('scroll', h, { passive: true })
    return () => el.removeEventListener('scroll', h)
  }, [loc.pathname])
  const toggleFull = () => {
    api.fullscreen().then(setFull).catch(() => {
      if (!document.fullscreenElement) document.documentElement.requestFullscreen?.().then(() => setFull(true)).catch(() => {})
      else document.exitFullscreen?.().then(() => setFull(false)).catch(() => {})
    })
  }

  const overArt = BROWSE_ROUTES.has(loc.pathname) || loc.pathname === '/player' || loc.pathname.startsWith('/title/')
  return (
    <header
      className={`pointer-events-none absolute inset-x-0 top-0 z-30 flex h-16 items-center justify-between gap-4 px-4 transition-[background,box-shadow] duration-200 select-none sm:px-6 ${
        scrolled ? 'bg-canvas/80 shadow-[inset_0_-1px_0_var(--hairline)] backdrop-blur-xl' : overArt ? 'bg-gradient-to-b from-black/45 to-transparent' : ''
      }`}
    >
      <div className="pointer-events-auto flex min-w-0 flex-1 items-center gap-3">
        <div className={`hidden items-center gap-1 rounded-lg border p-0.5 backdrop-blur-xl sm:flex ${SURFACE.split(' ').slice(0, 2).join(' ')}`}>
          <button type="button" onClick={() => nav(-1)} aria-label="Go back" className={`flex h-[30px] w-[30px] items-center justify-center rounded-md text-muted transition-colors hover:bg-ink/10 hover:text-ink ${FOCUS}`}>
            <ChevronLeft className="h-4 w-4" strokeWidth={1.75} />
          </button>
          <button type="button" onClick={() => nav(1)} aria-label="Go forward" className={`flex h-[30px] w-[30px] items-center justify-center rounded-md text-muted transition-colors hover:bg-ink/10 hover:text-ink ${FOCUS}`}>
            <ChevronRight className="h-4 w-4" strokeWidth={1.75} />
          </button>
        </div>
        <button
          type="button"
          onClick={openPalette}
          aria-label="Search, paste a link, or run a command"
          aria-keyshortcuts="Control+K Meta+K"
          className={`group flex h-9 w-full max-w-[300px] items-center gap-2.5 rounded-full border border-white/[0.12] bg-white/[0.06] px-3.5 text-left backdrop-blur-xl transition-colors hover:bg-white/[0.1] ${FOCUS}`}
        >
          <Search className="h-4 w-4 shrink-0 text-muted transition-colors group-hover:text-ink" aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate text-[13px] font-medium text-muted group-hover:text-ink-2">Search or paste a link</span>
          <kbd aria-hidden="true" className="shrink-0 rounded-md border border-white/[0.12] bg-white/[0.05] px-1.5 py-0.5 font-mono text-[10px] font-medium leading-none text-faint">{isMac ? '⌘K' : 'Ctrl K'}</kbd>
        </button>
      </div>
      <div className="pointer-events-auto flex shrink-0 items-center gap-2.5">
        {bell}
        <button type="button" onClick={toggleFull} aria-label={full ? 'Exit fullscreen' : 'Enter fullscreen'} className={`hidden sm:flex h-9 w-9 items-center justify-center rounded-lg border backdrop-blur-xl transition-colors ${SURFACE} ${FOCUS}`}>
          {full ? <Minimize2 className="h-4 w-4" strokeWidth={1.75} /> : <Maximize2 className="h-4 w-4" strokeWidth={1.75} />}
        </button>
        {account}
      </div>
    </header>
  )
})
