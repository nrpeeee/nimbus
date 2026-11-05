import { Component, memo, useEffect, useRef, useState, type ReactNode } from 'react'
import { HashRouter, NavLink, Route, Routes, useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { SkipLink } from '../components/a11y'
import { AppProviders, useAsync, usePlayer } from './state'
import { Avatar, ProfileGate, useProfiles } from './profiles'
import { api } from '../services/api'
import { MADE_BY } from './credit'
import { BrandMark } from '../components/ui'
import { titleHref } from '../services/format'
import * as Icon from '../components/Icons'
import { NowPlayingBar } from '../features/player/NowPlayingBar'
import { MediaKeyBridge } from '../features/player/MediaKeyBridge'
import { HomePage } from '../features/home/HomePage'
import { DiscoverPage } from '../features/discover/DiscoverPage'
import { SearchPage } from '../features/search/SearchPage'
import { DetailsPage } from '../features/details/DetailsPage'
import { LibraryPage } from '../features/library/LibraryPage'
import { AddonsPage } from '../features/providers/AddonsPage'
import { PlayerPage } from '../features/player/PlayerPage'
import { VideoOverlay } from '../features/player/VideoOverlay'
import { SettingsPage } from '../features/settings/SettingsPage'

/**
 * If a page throws while rendering, React unmounts the whole tree and leaves a blank window.
 * Catch it here so the sidebar and top bar keep working and the user can retry or navigate away.
 */
class RouteBoundary extends Component<{ resetKey: string; children: ReactNode }, { error: Error | null }> {
  state: { error: Error | null } = { error: null }

  static getDerivedStateFromError(error: Error) {
    return { error }
  }

  componentDidUpdate(prev: { resetKey: string }) {
    if (this.state.error && prev.resetKey !== this.props.resetKey) this.setState({ error: null })
  }

  render() {
    if (!this.state.error) return this.props.children
    return (
      <div role="alert" style={{ padding: '48px 32px', maxWidth: 560 }}>
        <h1 style={{ fontSize: 24, fontWeight: 700 }}>This page hit a problem</h1>
        <p className="muted" style={{ margin: '8px 0 18px' }}>
          {this.state.error.message || 'Something went wrong while drawing this page.'}
        </p>
        <button className="btn primary" onClick={() => this.setState({ error: null })}>Try again</button>
      </div>
    )
  }
}

const NAV = [
  { to: '/', label: 'Home', icon: Icon.Home, end: true },
  { to: '/discover', label: 'Discover', icon: Icon.Compass },
  { to: '/library', label: 'Library', icon: Icon.Library },
]

const Sidebar = memo(function Sidebar() {
  const engine = useAsync(() => api.engine(), [])
  const { view, active, openPicker } = useProfiles()
  return (
    <aside className="sidebar">
      <div className="brand">
        <BrandMark />
        <div className="brand-text">
          <span>Nimbus</span>
          <span className="by">by {MADE_BY}</span>
        </div>
      </div>
      {NAV.map((n) => (
        <NavLink key={n.to} to={n.to} end={n.end} className={({ isActive }) => `nav-item${isActive ? ' active' : ''}`}>
          <n.icon />
          <span>{n.label}</span>
        </NavLink>
      ))}
      <div className="nav-label">Manage</div>
      <NavLink to="/addons" className={({ isActive }) => `nav-item${isActive ? ' active' : ''}`}>
        <Icon.Puzzle />
        <span>Add-ons</span>
      </NavLink>
      <NavLink to="/settings" className={({ isActive }) => `nav-item${isActive ? ' active' : ''}`}>
        <Icon.Gear />
        <span>Settings</span>
      </NavLink>
      <div className="sidebar-spacer" />
      {active && view && view.profiles.length > 1 && (
        <button className="profile-chip" onClick={openPicker} title="Switch profile" aria-label={`${active.name}. Switch profile`}>
          <Avatar profile={active} size={26} />
          <span>{active.name}</span>
        </button>
      )}
      <div className="sidebar-foot" title={engine.data?.detail}>
        <i className={`dot${engine.data && !engine.data.available ? ' off' : ''}`} />
        <span>{engine.data ? (engine.data.available ? 'Player ready' : 'libmpv missing') : 'Checking player…'}</span>
      </div>
    </aside>
  )
})

const TopBar = memo(function TopBar() {
  const nav = useNavigate()
  const loc = useLocation()
  const [params] = useSearchParams()
  const [q, setQ] = useState(loc.pathname === '/search' ? params.get('q') ?? '' : '')
  const input = useRef<HTMLInputElement>(null)
  // Search belongs to browsing: Home, Discover, Library, the results page and title pages. Not Add-ons, Settings or the player.
  const showSearch = ['/', '/discover', '/library', '/search'].includes(loc.pathname) || loc.pathname.startsWith('/title/')
  useEffect(() => {
    if (loc.pathname !== '/search') setQ('')
  }, [loc.pathname])
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        input.current?.focus()
      }
    }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [])
  return (
    <div className="topbar">
      <div className="nav-arrows">
        <button className="icon-btn" onClick={() => nav(-1)} aria-label="Back"><Icon.ChevronLeft /></button>
        <button className="icon-btn" onClick={() => nav(1)} aria-label="Forward"><Icon.ChevronRight /></button>
      </div>
      {showSearch && (
      <form
        className="searchbox"
        role="search"
        onSubmit={(e) => {
          e.preventDefault()
          if (q.trim()) nav(`/search?q=${encodeURIComponent(q.trim())}`)
        }}
      >
        <Icon.Search />
        <input ref={input} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search movies and series" aria-label="Search" maxLength={200} />
        <span className="kbd">Ctrl K</span>
      </form>
      )}
    </div>
  )
})

// Pages don't depend on the player: keep them out of the re-render that every position update (about twice a
// second while playing) triggers here.
const RoutesView = memo(function RoutesView() {
  return (
    <Routes>
      <Route path="/" element={<HomePage />} />
      <Route path="/discover" element={<DiscoverPage />} />
      <Route path="/search" element={<SearchPage />} />
      <Route path="/title/:type/:id" element={<DetailsPage />} />
      <Route path="/library" element={<LibraryPage />} />
      <Route path="/addons" element={<AddonsPage />} />
      <Route path="/player" element={<PlayerPage />} />
      <Route path="/settings" element={<SettingsPage />} />
    </Routes>
  )
})

function Shell() {
  const loc = useLocation()
  const engine = useAsync(() => api.engine(), [])
  const { view } = usePlayer()
  // Embedded video (Windows): the player takes over the whole window and the
  // page goes transparent so the video underneath shows through.
  const videoMode = loc.pathname === '/player' && !!engine.data?.embedded && !!view?.nowPlaying
  useEffect(() => {
    document.documentElement.classList.toggle('video-mode', videoMode)
  }, [videoMode])

  // When playback ends (or the player window is closed) while the Player page
  // is open, return to the title that was playing.
  const nav = useNavigate()
  const lastTitle = useRef<string | null>(null)
  const np = view?.nowPlaying
  if (np) lastTitle.current = titleHref(np.summary.mediaType, np.summary.id, np.summary.providerId)
  useEffect(() => {
    if (view && !np && loc.pathname === '/player' && lastTitle.current) {
      const to = lastTitle.current
      lastTitle.current = null
      if (engine.data?.embedded) api.fullscreen(false).catch(() => {})
      nav(to, { replace: true })
    }
  }, [view, np, loc.pathname, engine.data, nav])
  const content = useRef<HTMLDivElement>(null)
  useEffect(() => {
    content.current?.scrollTo({ top: 0 })
  }, [loc.pathname])
  const flush = loc.pathname.startsWith('/title/')
  if (videoMode) return <VideoOverlay />
  return (
    <div className="shell">
      <SkipLink target="content" />
      <Sidebar />
      <main className="main">
        <TopBar />
        <div ref={content} id="content" tabIndex={-1} className={`content${flush ? ' flush' : ''}`}>
          <RouteBoundary resetKey={loc.pathname}>
            <RoutesView />
          </RouteBoundary>
        </div>
        {loc.pathname !== '/player' && <NowPlayingBar />}
        <MediaKeyBridge />
      </main>
    </div>
  )
}

export function App() {
  return (
    <HashRouter>
      <AppProviders>
        <ProfileGate>
          <Shell />
        </ProfileGate>
      </AppProviders>
    </HashRouter>
  )
}
