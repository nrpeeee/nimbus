import { Component, Suspense, lazy, memo, useEffect, useRef, useState, type ReactNode } from 'react'
import { HashRouter, NavLink, Route, Routes, useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { SkipLink } from '../components/a11y'
import { AppProviders, useAsync, usePlaybackSession } from './state'
import { Avatar, ProfileGate, useProfiles } from './profiles'
import { api } from '../services/api'
import { NimbusLogo } from '../components/NimbusLogo'
import { CommandPalette, openPalette } from '../components/CommandPalette'
import { useSpatialNav } from './spatialNav'
import { titleHref } from '../services/format'
import * as Icon from '../components/Icons'
import { NowPlayingBar } from '../features/player/NowPlayingBar'
import { MediaKeyBridge } from '../features/player/MediaKeyBridge'
import { HomePage } from '../features/home/HomePage'
import { SearchPage } from '../features/search/SearchPage'
import { DetailsPage } from '../features/details/DetailsPage'
import { PlayerPage } from '../features/player/PlayerPage'
import { VideoOverlay } from '../features/player/VideoOverlay'
import { Loading } from '../components/ui'

// The sidebar and the shell both want the engine info; ask the backend once.
let engineCall: ReturnType<typeof api.engine> | null = null
const loadEngine = () =>
  (engineCall ??= api.engine().catch((e) => {
    engineCall = null
    throw e
  }))

// Home, titles, search and the player are in the main bundle: they are what opens first and what playback needs.
// The other pages load as separate chunks, fetched in the background once the app is idle (see prefetchPages), so
// startup parses less code and the first visit to them is still instant.
const loadDiscover = () => import('../features/discover/DiscoverPage')
const loadLibrary = () => import('../features/library/LibraryPage')
const loadAddons = () => import('../features/providers/AddonsPage')
const loadSettings = () => import('../features/settings/SettingsPage')
const DiscoverPage = lazy(() => loadDiscover().then((m) => ({ default: m.DiscoverPage })))
const LibraryPage = lazy(() => loadLibrary().then((m) => ({ default: m.LibraryPage })))
const AddonsPage = lazy(() => loadAddons().then((m) => ({ default: m.AddonsPage })))
const SettingsPage = lazy(() => loadSettings().then((m) => ({ default: m.SettingsPage })))

function prefetchPages() {
  const run = () => [loadDiscover, loadLibrary, loadAddons, loadSettings].forEach((load) => load().catch(() => {}))
  if ('requestIdleCallback' in window) window.requestIdleCallback(run, { timeout: 4000 })
  else setTimeout(run, 1500)
}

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
  const engine = useAsync(loadEngine, [])
  const { view, active, openPicker } = useProfiles()
  return (
    <aside className="sidebar">
      <div className="brand">
        <NimbusLogo size={28} className="brand-mark" decorative />
        <div className="brand-text">
          <span>Nimbus</span>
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
        <button className="profile-chip" onClick={openPicker} title="Switch profile">
          <Avatar profile={active} size={26} />
          <span>{active.name}<span className="sr-only">, switch profile</span></span>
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
  // Search belongs to browsing: Home, Discover, Library, the results page and title pages. Not Add-ons, Settings or the player.
  // (Ctrl+K opens the same palette from anywhere.)
  const showSearch = ['/', '/discover', '/library', '/search'].includes(loc.pathname) || loc.pathname.startsWith('/title/')
  const query = loc.pathname === '/search' ? params.get('q') ?? '' : ''
  // On Home, title pages and the player page the artwork runs edge to edge under this bar; once the page scrolls the bar
  // frosts so it stays readable.
  const onHome = loc.pathname === '/' || loc.pathname === '/player' || loc.pathname.startsWith('/title/')
  const [scrolled, setScrolled] = useState(false)
  useEffect(() => {
    setScrolled(false)
    if (!onHome) return
    const el = document.getElementById('content')
    if (!el) return
    const h = () => setScrolled(el.scrollTop > 120)
    el.addEventListener('scroll', h, { passive: true })
    return () => el.removeEventListener('scroll', h)
  }, [onHome, loc.pathname])
  return (
    <div className={`topbar${onHome ? ' overlay' : ''}${onHome && scrolled ? ' scrolled' : ''}`}>
      <div className="nav-arrows">
        <button className="icon-btn" onClick={() => nav(-1)} aria-label="Back"><Icon.ChevronLeft /></button>
        <button className="icon-btn" onClick={() => nav(1)} aria-label="Forward"><Icon.ChevronRight /></button>
      </div>
      {showSearch && (
        // Looks like a search field and opens the command palette, which searches titles and everything else.
        <button className="searchbox" onClick={openPalette} aria-haspopup="dialog" aria-keyshortcuts="Control+K">
          <Icon.Search />
          <span className={`searchbox-text${query ? '' : ' placeholder'}`}>{query || 'Search movies, series, settings…'}</span>
          <span className="kbd">Ctrl K</span>
        </button>
      )}
    </div>
  )
})

// Pages don't depend on the player: keep them out of the re-render that every position update (about twice a
// second while playing) triggers here.
const RoutesView = memo(function RoutesView() {
  useEffect(prefetchPages, [])
  return (
    <Suspense fallback={<Loading />}>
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
    </Suspense>
  )
})

function Shell() {
  const loc = useLocation()
  const engine = useAsync(loadEngine, [])
  const { loaded, nowPlaying: np } = usePlaybackSession()
  // Embedded video (Windows): the player takes over the whole window and the
  // page goes transparent so the video underneath shows through.
  const videoMode = loc.pathname === '/player' && !!engine.data?.embedded && !!np
  useEffect(() => {
    document.documentElement.classList.toggle('video-mode', videoMode)
    // Not left behind if the shell is torn down (a profile switch remounts it) while video mode is on.
    return () => document.documentElement.classList.remove('video-mode')
  }, [videoMode])

  // When playback ends (or the player window is closed) while the Player page
  // is open, return to the title that was playing.
  const nav = useNavigate()
  const lastTitle = useRef<string | null>(null)
  if (np) lastTitle.current = titleHref(np.summary.mediaType, np.summary.id, np.summary.providerId)
  useEffect(() => {
    if (loaded && !np && loc.pathname === '/player' && lastTitle.current) {
      const to = lastTitle.current
      lastTitle.current = null
      if (engine.data?.embedded) api.fullscreen(false).catch(() => {})
      nav(to, { replace: true })
    }
  }, [loaded, np, loc.pathname, engine.data, nav])
  const content = useRef<HTMLDivElement>(null)
  useEffect(() => {
    content.current?.scrollTo({ top: 0 })
  }, [loc.pathname])
  useSpatialNav()
  const flush = loc.pathname.startsWith('/title/')
  if (videoMode) {
    // The media keys and Ctrl+K keep working over the video.
    return (
      <>
        <VideoOverlay />
        <MediaKeyBridge />
        <CommandPalette />
      </>
    )
  }
  return (
    <div className="shell">
      <SkipLink target="content" />
      <Sidebar />
      <main className="main">
        <TopBar />
        <div ref={content} id="content" tabIndex={-1} className={`content${flush ? ' flush' : ''}${loc.pathname === '/' ? ' home' : ''}`}>
          <RouteBoundary resetKey={loc.pathname}>
            <RoutesView />
          </RouteBoundary>
        </div>
        {loc.pathname !== '/player' && <NowPlayingBar />}
        <MediaKeyBridge />
        <CommandPalette />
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
