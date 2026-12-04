import { memo, useCallback, useEffect, useState, type ReactNode } from 'react'
import { NavLink, useNavigate } from 'react-router-dom'
import { Bookmark, Compass, Home, Puzzle, Radio, Search, Settings, type LucideIcon } from 'lucide-react'
import { api } from '../services/api'
import { useAppEvents } from '../app/state'
import { Avatar, useProfiles } from '../app/profiles'
import type { EngineStatus } from '../services/types'
import { NimbusLogo } from './NimbusLogo'
import { openPalette } from './CommandPalette'

interface NavItem {
  to: string
  label: string
  icon: LucideIcon
  end?: boolean
}

const PRIMARY: NavItem[] = [
  { to: '/', label: 'Home', icon: Home, end: true },
  { to: '/discover', label: 'Discover', icon: Compass },
  { to: '/library', label: 'Library', icon: Bookmark },
  { to: '/live', label: 'Live', icon: Radio },
  { to: '/addons', label: 'Extensions', icon: Puzzle },
]

const ITEM =
  'group relative flex h-11 w-11 items-center justify-center rounded-xl transition-all duration-200 nimbus-focus cursor-pointer'
const ITEM_IDLE = 'text-muted hover:bg-white/[0.06] hover:text-pearl'
const ITEM_ACTIVE = 'bg-pearl text-canvas shadow-[0_0_24px_rgba(110,139,255,0.35)]'

/** The label that slides out to the right of a rail button on hover or keyboard focus. */
function Tip({ children }: { children: ReactNode }) {
  return (
    <span
      aria-hidden="true"
      className="pointer-events-none absolute left-14 z-10 whitespace-nowrap rounded-lg border border-white/10 bg-panel px-2.5 py-1 text-xs font-medium text-pearl opacity-0 shadow-xl transition-all duration-150 -translate-x-1 group-hover:translate-x-0 group-hover:opacity-100 group-focus-visible:translate-x-0 group-focus-visible:opacity-100"
    >
      {children}
    </span>
  )
}

/**
 * How many favorites and enabled add-ons there are (read out with the rail buttons), and whether any add-on provides
 * a TV or channel catalog (the Live item shows only then). Kept current as they change.
 */
function useRailCounts() {
  const [counts, setCounts] = useState<{ saved: number; addons: number; live: boolean } | null>(null)
  const load = useCallback(() => {
    Promise.all([api.library(), api.providers(), api.discoverCatalogs()])
      .then(([lib, providers, catalogs]) =>
        setCounts({
          saved: lib.favorites.length,
          addons: providers.filter((p) => p.enabled).length,
          live: catalogs.some((c) => c.catalog.mediaType === 'tv' || c.catalog.mediaType === 'channel'),
        }),
      )
      .catch(() => {})
  }, [])
  useEffect(load, [load])
  useAppEvents((e) => {
    if (e.kind === 'libraryChanged' || e.kind === 'providersChanged') load()
  })
  return counts
}

/**
 * The floating glass rail on the left: brand, the main sections, then search, profile and settings. Replaces the old
 * sidebar; the player status and profile switch that lived in its footer are at the bottom here.
 */
export const NavRail = memo(function NavRail({ engine }: { engine: EngineStatus | null }) {
  const nav = useNavigate()
  const { view, active, openPicker } = useProfiles()
  const counts = useRailCounts()
  const hint = (to: string) => {
    if (!counts) return ''
    if (to === '/library' && counts.saved > 0) return ` (${counts.saved} saved)`
    if (to === '/addons') return ` (${counts.addons} enabled)`
    return ''
  }
  const playerNote = engine ? (engine.available ? 'Player ready' : 'Player unavailable: libmpv is missing') : 'Checking player…'

  return (
    <aside
      aria-label="Primary navigation"
      className="fixed bottom-4 left-4 top-4 z-40 flex w-[68px] flex-col items-center justify-between rounded-[22px] py-5 nimbus-glass shadow-[0_24px_60px_rgba(0,0,0,0.65)]"
    >
      <button
        type="button"
        onClick={() => nav('/')}
        aria-label="Nimbus home"
        className="group relative flex h-12 w-13 cursor-pointer items-center justify-center rounded-xl transition-transform duration-200 hover:scale-105 nimbus-focus"
      >
        <NimbusLogo size={44} decorative />
      </button>

      <nav className="flex flex-col items-center gap-3">
        {PRIMARY.filter((item) => item.to !== '/live' || counts?.live).map((item) => (
          <NavLink
            key={item.to}
            to={item.to}
            end={item.end}
            aria-label={`${item.label}${hint(item.to)}`}
            className={({ isActive }) => `${ITEM} ${isActive ? ITEM_ACTIVE : ITEM_IDLE}`}
          >
            {({ isActive }) => (
              <>
                <item.icon className="h-5 w-5" strokeWidth={isActive ? 2.25 : 1.75} aria-hidden="true" />
                {isActive && <span aria-hidden="true" className="absolute -left-3 h-5 w-1 rounded-r-full bg-celeste" />}
                <Tip>{item.label}</Tip>
              </>
            )}
          </NavLink>
        ))}
      </nav>

      <div className="flex flex-col items-center gap-3">
        <button
          type="button"
          onClick={openPalette}
          aria-label="Search"
          aria-haspopup="dialog"
          aria-keyshortcuts="Control+K"
          className={`${ITEM} ${ITEM_IDLE}`}
        >
          <Search className="h-5 w-5" strokeWidth={1.75} aria-hidden="true" />
          <Tip>
            Search <kbd className="ml-1 font-mono text-[10px] text-muted">Ctrl+K</kbd>
          </Tip>
        </button>

        {active && view && view.profiles.length > 1 && (
          <button type="button" onClick={openPicker} aria-label={`${active.name}, switch profile`} className={`${ITEM} ${ITEM_IDLE}`}>
            <Avatar profile={active} size={28} />
            <Tip>Switch profile</Tip>
          </button>
        )}

        <NavLink
          to="/settings"
          aria-label={`Settings. ${playerNote}`}
          className={({ isActive }) => `${ITEM} ${isActive ? ITEM_ACTIVE : ITEM_IDLE}`}
        >
          <Settings className="h-5 w-5" strokeWidth={1.75} aria-hidden="true" />
          {/* The player's state, which the old sidebar footer showed: a quiet dot when it's ready, amber when not. */}
          <span
            aria-hidden="true"
            className={`absolute right-1.5 top-1.5 h-2 w-2 rounded-full ring-2 ring-canvas ${
              !engine ? 'bg-muted' : engine.available ? 'bg-ok' : 'bg-warn'
            }`}
          />
          <Tip>
            Settings <span className="ml-1 text-muted">· {playerNote}</span>
          </Tip>
        </NavLink>
      </div>
    </aside>
  )
})
