import { memo, useCallback, useEffect, useState, type ReactNode } from 'react'
import { NavLink, useNavigate } from 'react-router-dom'
import { Bookmark, Compass, Home, Puzzle, Radio, Search, Settings, type LucideIcon } from 'lucide-react'
import { api } from '../services/api'
import { useAppEvents } from '../app/state'
import { Avatar, useProfiles } from '../app/profiles'
import type { EngineStatus } from '../services/types'
import { isLiveType } from '../services/format'
import { NimbusLogo } from './NimbusLogo'
import { openPalette } from './CommandPalette'
import { Kbd } from './controls'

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
]

const ICON = 'h-[21px] w-[21px]'
const ITEM =
  'group relative flex h-11 w-11 items-center justify-center rounded-lg transition-colors duration-150 nimbus-focus cursor-pointer select-none'
const ITEM_IDLE = 'text-muted hover:bg-white/[0.06] hover:text-pearl'
const ITEM_ACTIVE = 'bg-raised text-pearl shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]'

/** The label that slides out to the right of a rail button on hover or keyboard focus. */
function Tip({ children }: { children: ReactNode }) {
  return (
    <span
      aria-hidden="true"
      className="pointer-events-none absolute left-[52px] z-10 whitespace-nowrap rounded-md border border-white/10 bg-raised px-2 py-1 text-xs font-medium text-pearl opacity-0 shadow-float transition-opacity duration-150 group-hover:opacity-100 group-focus-visible:opacity-100"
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
          addons: providers.filter((p) => p.enabled && !p.problem).length,
          live: catalogs.some((c) => isLiveType(c.catalog.mediaType)),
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
 * The rail docked to the left edge: brand, the main sections, then search, profile and settings. Replaces the old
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
      data-nav-rail
      aria-label="Primary navigation"
      className="fixed inset-y-0 left-0 z-40 flex w-(--rail-w) flex-col items-center justify-between border-r border-white/[0.08] bg-well pb-2 pt-1"
    >
      <button
        type="button"
        data-nav
        onClick={() => nav('/')}
        aria-label="Nimbus home"
        className="group relative flex h-9 w-11 cursor-pointer items-center justify-center rounded-lg transition-colors hover:bg-white/[0.06] nimbus-focus"
      >
        <NimbusLogo size={28} decorative />
      </button>

      <nav className="mb-auto mt-3 flex flex-col items-center gap-1.5">
        {PRIMARY.filter((item) => item.to !== '/live' || counts?.live).map((item) => (
          <NavLink
            key={item.to}
            to={item.to}
            end={item.end}
            data-nav
            aria-label={`${item.label}${hint(item.to)}`}
            className={({ isActive }) => `${ITEM} ${isActive ? ITEM_ACTIVE : ITEM_IDLE}`}
          >
            {({ isActive }) => (
              <>
                <item.icon className={ICON} aria-hidden="true" />
                {isActive && <span aria-hidden="true" className="absolute -left-1.5 h-5 w-0.5 rounded-r bg-accent" />}
                <Tip>{item.label}</Tip>
              </>
            )}
          </NavLink>
        ))}

        <button
          type="button"
          data-nav
          onClick={openPalette}
          aria-label="Search"
          aria-haspopup="dialog"
          aria-keyshortcuts="Control+K"
          className={`${ITEM} ${ITEM_IDLE}`}
        >
          <Search className={ICON} aria-hidden="true" />
          <Tip>
            Search <Kbd className="ml-1.5">Ctrl+K</Kbd>
          </Tip>
        </button>
      </nav>

      <div className="flex flex-col items-center gap-1.5">
        {active && view && view.profiles.length > 1 && (
          <button type="button" data-nav onClick={openPicker} aria-label={`${active.name}, switch profile`} className={`${ITEM} ${ITEM_IDLE}`}>
            <Avatar profile={active} size={26} />
            <Tip>Switch profile</Tip>
          </button>
        )}

        <NavLink
          to="/addons"
          data-nav
          aria-label={`Extensions${hint('/addons')}`}
          className={({ isActive }) => `${ITEM} ${isActive ? ITEM_ACTIVE : ITEM_IDLE}`}
        >
          {({ isActive }) => (
            <>
              <Puzzle className={ICON} aria-hidden="true" />
              {isActive && <span aria-hidden="true" className="absolute -left-1.5 h-5 w-0.5 rounded-r bg-accent" />}
              <Tip>Extensions</Tip>
            </>
          )}
        </NavLink>

        <NavLink
          to="/settings"
          data-nav
          aria-label={`Settings. ${playerNote}`}
          className={({ isActive }) => `${ITEM} ${isActive ? ITEM_ACTIVE : ITEM_IDLE}`}
        >
          {({ isActive }) => (
            <>
              <Settings className={ICON} aria-hidden="true" />
              {isActive && <span aria-hidden="true" className="absolute -left-1.5 h-5 w-0.5 rounded-r bg-accent" />}
              {/* The player's state, which the old sidebar footer showed: a quiet dot when it's ready, amber when not. */}
              <span
                aria-hidden="true"
                className={`absolute right-2 top-2 h-2 w-2 rounded-full ring-2 ring-well ${
                  !engine ? 'bg-muted' : engine.available ? 'bg-ok' : 'bg-warn'
                }`}
              />
              <Tip>
                Settings <span className="ml-1 text-muted">· {playerNote}</span>
              </Tip>
            </>
          )}
        </NavLink>
      </div>
    </aside>
  )
})
