import { NimbusLogo } from './NimbusLogo'
import { useEffect, useMemo, useState } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { Bookmark, Compass, Film, PanelLeftClose, PanelLeftOpen, PlayCircle, Puzzle, Radio, Settings, Tv } from 'lucide-react'
import { api } from '../services/api'
import { useAppEvents, useAsync } from '../app/state'

const KEY = 'nimbus.sidebar'

interface Item {
  id: string
  to: string
  label: string
  icon: typeof Compass
  /** Which address makes this item the active one (path, plus an optional query that must be present or absent). */
  path: string
  query?: string
  notQuery?: string
  count?: number
}

/** Collapsed state is remembered; a narrow window starts collapsed so the page keeps its room. */
function useCollapsed() {
  const [collapsed, setCollapsed] = useState(() => {
    try {
      const v = localStorage.getItem(KEY)
      if (v === '1' || v === '0') return v === '1'
    } catch {
      /* storage unavailable */
    }
    return window.innerWidth < 1000
  })
  useEffect(() => {
    try {
      localStorage.setItem(KEY, collapsed ? '1' : '0')
    } catch {
      /* storage unavailable */
    }
  }, [collapsed])
  return [collapsed, setCollapsed] as const
}

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent'

function NavItem({ item, active, collapsed }: { item: Item; active: boolean; collapsed: boolean }) {
  const Icon = item.icon
  return (
    <Link
      to={item.to}
      aria-label={collapsed ? item.label : undefined}
      title={collapsed ? item.label : undefined}
      aria-current={active ? 'page' : undefined}
      className={`group relative flex w-full items-center whitespace-nowrap rounded-xl text-[13.5px] transition-all duration-200 ${FOCUS} ${
        collapsed ? 'h-11 justify-center' : 'h-11 justify-between gap-3 px-3.5'
      } ${
        active
          ? 'bg-white/[0.09] font-semibold text-ink shadow-[inset_0_0_0_1px_rgba(255,255,255,0.09),0_8px_24px_-12px_var(--accent)]'
          : 'font-medium text-muted hover:bg-white/[0.06] hover:text-ink'
      }`}
    >
      <span className={`flex items-center ${collapsed ? '' : 'gap-3'}`}>
        <Icon className={`h-[18px] w-[18px] shrink-0 transition-colors ${active ? 'text-accent' : 'text-faint group-hover:text-ink-2'}`} strokeWidth={active ? 2.1 : 1.65} aria-hidden="true" />
        {!collapsed && <span>{item.label}</span>}
      </span>
      {!collapsed && item.count !== undefined && <span className="num text-[11px] font-medium text-faint">{item.count}</span>}
    </Link>
  )
}

function Group({ label, items, collapsed, isActive }: { label: string; items: Item[]; collapsed: boolean; isActive: (i: Item) => boolean }) {
  return (
    <nav aria-label={label}>
      {collapsed ? (
        <div role="separator" className="mx-auto mb-2 mt-1 h-px w-5 bg-white/[0.1] first:hidden" />
      ) : (
        <p className="mb-1.5 px-3.5 text-[10.5px] font-semibold uppercase tracking-[0.18em] text-faint">{label}</p>
      )}
      <div className="space-y-1">{items.map((i) => <NavItem key={i.id} item={i} active={isActive(i)} collapsed={collapsed} />)}</div>
    </nav>
  )
}

/** Add-ons and Settings: small icon buttons in a pill, out of the way of discovery. */
function Utility({ items, collapsed, isActive }: { items: Item[]; collapsed: boolean; isActive: (i: Item) => boolean }) {
  return (
    <nav aria-label="Utilities" className={`flex gap-1 rounded-2xl border border-white/[0.07] bg-white/[0.035] p-1 ${collapsed ? 'flex-col' : 'flex-row'}`}>
      {items.map((i) => {
        const Icon = i.icon
        const on = isActive(i)
        return (
          <Link
            key={i.id}
            to={i.to}
            aria-label={i.label}
            title={i.label}
            aria-current={on ? 'page' : undefined}
            className={`flex h-10 flex-1 items-center justify-center gap-2 rounded-xl text-[12.5px] font-medium transition-colors ${FOCUS} ${on ? 'bg-white/[0.1] text-ink' : 'text-muted hover:bg-white/[0.07] hover:text-ink'}`}
          >
            <Icon className={`h-[17px] w-[17px] shrink-0 ${on ? 'text-accent' : ''}`} strokeWidth={1.7} aria-hidden="true" />
            {!collapsed && <span>{i.label}</span>}
          </Link>
        )
      })}
    </nav>
  )
}

/**
 * The floating rail: a frosted glass capsule inset from the window edge. Browse on top, personal shelves below it,
 * and Add-ons / Settings tucked into a compact cluster at the bottom.
 */
export function Sidebar() {
  const [collapsed, setCollapsed] = useCollapsed()
  const loc = useLocation()
  const catalogs = useAsync(() => api.discoverCatalogs().catch(() => []), [])
  const lib = useAsync(() => api.library().catch(() => null), [])
  useAppEvents((e) => {
    if (e.kind === 'libraryChanged') lib.reload()
    if (e.kind === 'providersChanged') catalogs.reload()
  })
  const hasLive = (catalogs.data ?? []).some((c) => c.catalog.mediaType === 'channel' || c.catalog.mediaType === 'tv')

  const groups = useMemo(() => {
    const browse: Item[] = [
      { id: 'discover', to: '/', label: 'Discover', icon: Compass, path: '/' },
      { id: 'movies', to: '/movies', label: 'Movies', icon: Film, path: '/movies' },
      { id: 'series', to: '/series', label: 'TV Shows', icon: Tv, path: '/series' },
    ]
    if (hasLive) browse.push({ id: 'live', to: '/discover?type=channel', label: 'Channels', icon: Radio, path: '/discover', query: 'type=channel' })
    const personal: Item[] = [
      { id: 'watching', to: '/watching', label: 'Continue Watching', icon: PlayCircle, path: '/watching' },
      { id: 'library', to: '/library', label: 'Library', icon: Bookmark, path: '/library', count: lib.data?.favorites.length },
    ]
    const utility: Item[] = [
      { id: 'addons', to: '/addons', label: 'Add-ons', icon: Puzzle, path: '/addons' },
      { id: 'settings', to: '/settings', label: 'Settings', icon: Settings, path: '/settings' },
    ]
    return { browse, personal, utility }
  }, [hasLive, lib.data])

  const isActive = (i: Item) => {
    if (loc.pathname !== i.path) return false
    if (i.query && !loc.search.includes(i.query)) return false
    if (i.notQuery && loc.search.includes(i.notQuery)) return false
    return true
  }

  return (
    <div className={`relative z-30 h-full shrink-0 p-3 pr-0 transition-[width] duration-300 ease-out ${collapsed ? 'w-[88px]' : 'w-[240px]'}`}>
      <aside
        data-collapsed={collapsed}
        className="flex h-full flex-col justify-between rounded-[26px] border border-white/[0.09] bg-[#0E1018]/75 bg-[linear-gradient(180deg,rgba(255,255,255,0.06),rgba(255,255,255,0.02))] p-3 shadow-[0_24px_60px_-20px_rgba(0,0,0,0.7),inset_0_1px_0_rgba(255,255,255,0.08)] backdrop-blur-2xl select-none"
      >
        <div className="min-h-0 space-y-5 overflow-y-auto">
          <div className={`flex items-center ${collapsed ? 'flex-col gap-3 pt-1' : 'justify-between pl-1 pr-0.5 pt-1'}`}>
            <Link to="/" aria-label="Nimbus home" title="Nimbus" className={`rounded-full transition-transform duration-200 hover:scale-[1.04] ${FOCUS}`}>
              <NimbusLogo size={collapsed ? 48 : 56} decorative />
            </Link>
            <button
              type="button"
              onClick={() => setCollapsed((v) => !v)}
              aria-label={collapsed ? 'Expand navigation' : 'Collapse navigation'}
              aria-expanded={!collapsed}
              title={collapsed ? 'Expand navigation' : 'Collapse navigation'}
              className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-xl text-muted transition-colors hover:bg-white/[0.08] hover:text-ink ${FOCUS}`}
            >
              {collapsed ? <PanelLeftOpen className="h-4 w-4" strokeWidth={1.75} /> : <PanelLeftClose className="h-4 w-4" strokeWidth={1.75} />}
            </button>
          </div>
          <Group label="Browse" items={groups.browse} collapsed={collapsed} isActive={isActive} />
          <Group label="Personal" items={groups.personal} collapsed={collapsed} isActive={isActive} />
        </div>
        <Utility items={groups.utility} collapsed={collapsed} isActive={isActive} />
      </aside>
    </div>
  )
}
