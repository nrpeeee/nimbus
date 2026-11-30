import { Component, Suspense, lazy, memo, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { HashRouter, Link, NavLink, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { SkipLink } from '../components/a11y'
import { AppProviders, useAsync, usePlaybackSession } from './state'
import { Avatar, ProfileGate, useProfiles } from './profiles'
import { api } from '../services/api'
import { NimbusLogo } from '../components/NimbusLogo'
import { CommandPalette } from '../components/CommandPalette'
import { Popover } from '../components/Popover'
import { useSpatialNav } from './spatialNav'
import { titleHref } from '../services/format'
import { getDetails } from '../services/detailsCache'
import { setListsProfile } from '../services/userLists'
import type { MediaSummary } from '../services/types'
import * as Icon from '../components/Icons'
import { Art, Rating } from '../components/ui'
import { NowPlayingBar } from '../features/player/NowPlayingBar'
import { MediaKeyBridge } from '../features/player/MediaKeyBridge'
import { HomePage } from '../features/home/HomePage'
import { SearchPage } from '../features/search/SearchPage'
import { DetailsPage } from '../features/details/DetailsPage'
import { PlayerPage } from '../features/player/PlayerPage'
import { VideoOverlay } from '../features/player/VideoOverlay'
import { Loading } from '../components/ui'

// The account menu and the shell both want the engine info; ask the backend once.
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
const loadSettings = () => import('../features/settings/SettingsPage')
const DiscoverPage = lazy(() => loadDiscover().then((m) => ({ default: m.DiscoverPage })))
const LibraryPage = lazy(() => loadLibrary().then((m) => ({ default: m.LibraryPage })))
const SettingsPage = lazy(() => loadSettings().then((m) => ({ default: m.SettingsPage })))

function prefetchPages() {
  const run = () => [loadDiscover, loadLibrary, loadSettings].forEach((load) => load().catch(() => {}))
  if ('requestIdleCallback' in window) window.requestIdleCallback(run, { timeout: 4000 })
  else setTimeout(run, 1500)
}

/**
 * If a page throws while rendering, React unmounts the whole tree and leaves a blank window.
 * Catch it here so the top bar keeps working and the user can retry or navigate away.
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
      <div role="alert" className="page-error">
        <h1>This page hit a problem</h1>
        <p className="muted">{this.state.error.message || 'Something went wrong while drawing this page.'}</p>
        <button className="btn pill primary" onClick={() => this.setState({ error: null })}>Try again</button>
      </div>
    )
  }
}

const NAV = [
  { to: '/', label: 'Home', end: true },
  { to: '/discover', label: 'Discover' },
  { to: '/library', label: 'Library' },
  { to: '/addons', label: 'Add-ons' },
]

/** Episodes released in the last month, for series in the library. Computed from real details, once the app is idle. */
interface NewEpisodes { title: MediaSummary; count: number; latest: string }
const NEW_WINDOW_MS = 30 * 24 * 3600_000

function useNewEpisodes() {
  const [items, setItems] = useState<NewEpisodes[] | null>(null)
  useEffect(() => {
    let live = true
    const run = async () => {
      try {
        const lib = await api.library()
        const seen = new Set<string>()
        const series = [...lib.continueWatching.map((e) => e.summary), ...lib.favorites]
          .filter((m) => m.mediaType === 'series' && !seen.has(m.id) && (seen.add(m.id), true))
          .slice(0, 10)
        const now = Date.now()
        const found = await Promise.all(
          series.map(async (m) => {
            try {
              const v = await getDetails(m)
              const fresh = v.details.videos.filter((x) => {
                const t = x.released ? Date.parse(x.released) : NaN
                return Number.isFinite(t) && t <= now && now - t < NEW_WINDOW_MS
              })
              if (fresh.length === 0) return null
              const latest = fresh.map((x) => x.released!).sort().at(-1)!
              return { title: m, count: fresh.length, latest }
            } catch {
              return null
            }
          }),
        )
        if (live) setItems(found.filter((x): x is NewEpisodes => x !== null).sort((a, b) => b.latest.localeCompare(a.latest)))
      } catch {
        if (live) setItems([])
      }
    }
    const hasIdle = typeof window.requestIdleCallback === 'function'
    const handle = hasIdle ? window.requestIdleCallback(run, { timeout: 5000 }) : setTimeout(run, 2000)
    return () => {
      live = false
      if (hasIdle) window.cancelIdleCallback(handle)
      else clearTimeout(handle)
    }
  }, [])
  return items
}

function Notifications() {
  const items = useNewEpisodes()
  return (
    <Popover label="Notifications" badge={items?.length} className="notif-pop" trigger={<Icon.Bell />}>
      {(close) => (
        <>
          <div className="pop-head">
            <span className="pop-title">New episodes</span>
            <span className="faint">Last 30 days</span>
          </div>
          {items === null && <div className="pop-note">Checking your series…</div>}
          {items?.length === 0 && <div className="pop-note">Nothing new in your series. New episodes of shows you save or watch appear here.</div>}
          {items && items.length > 0 && (
            <ul className="pop-list">
              {items.map(({ title: m, count }) => (
                <li key={m.id}>
                  <Link className="notif" to={titleHref(m.mediaType, m.id, m.providerId)} onClick={close}>
                    <span className="notif-thumb"><Art src={m.poster} alt="" fallback="" /></span>
                    <span className="grow">
                      <span className="notif-name">{m.name}</span>
                      <span className="notif-meta">
                        {count} new episode{count > 1 ? 's' : ''}
                        <Rating value={m.rating} />
                      </span>
                    </span>
                    <Icon.ChevronRight className="notif-go" />
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </Popover>
  )
}

function AccountMenu() {
  const engine = useAsync(loadEngine, [])
  const { view, active, openPicker } = useProfiles()
  const ready = engine.data?.available
  return (
    <Popover
      label="Account and settings"
      className="account-pop"
      trigger={active ? <Avatar profile={active} size={28} /> : <Icon.User />}
    >
      {(close) => (
        <>
          {active && (
            <div className="account-head">
              <Avatar profile={active} size={36} />
              <div className="grow">
                <div className="account-name">{active.name}</div>
                {view && view.profiles.length > 1 && (
                  <button className="pop-link" onClick={() => (close(), openPicker())}>Switch profile</button>
                )}
              </div>
            </div>
          )}
          <nav className="pop-menu" aria-label="Account">
            <Link className="pop-row" to="/settings" onClick={close}><Icon.Gear /><span className="grow">Settings & preferences</span></Link>
            <Link className="pop-row" to="/addons" onClick={close}><Icon.Puzzle /><span className="grow">Manage add-ons</span></Link>
            <div className="pop-row static" title={engine.data?.detail}>
              <Icon.Play />
              <span className="grow">Player status</span>
              <span className={`status-pill${engine.data && !ready ? ' off' : ''}`}>
                <i className="dot" />
                {engine.data ? (ready ? 'Player ready' : 'libmpv missing') : 'Checking…'}
              </span>
            </div>
            <Link className="pop-row" to="/settings?tab=about" onClick={close}><Icon.Help /><span className="grow">Help & about</span></Link>
          </nav>
        </>
      )}
    </Popover>
  )
}

/** Pages whose artwork runs edge to edge under the bar. */
const fullBleed = (path: string) => path === '/' || path === '/player' || path.startsWith('/title/')

const TopNav = memo(function TopNav() {
  const nav = useNavigate()
  const loc = useLocation()
  // Over artwork the bar is clear; once the page scrolls it frosts so it stays readable.
  const [scrolled, setScrolled] = useState(false)
  useEffect(() => {
    setScrolled(false)
    const el = document.getElementById('content')
    if (!el) return
    const h = () => setScrolled(el.scrollTop > 24)
    el.addEventListener('scroll', h, { passive: true })
    return () => el.removeEventListener('scroll', h)
  }, [loc.pathname])
  return (
    <header className={`topnav${fullBleed(loc.pathname) ? ' over-art' : ''}${scrolled ? ' scrolled' : ''}`}>
      <div className="topnav-start">
        <div className="nav-arrows">
          <button className="icon-btn round glass" onClick={() => nav(-1)} aria-label="Back" title="Back"><Icon.ChevronLeft /></button>
          <button className="icon-btn round glass" onClick={() => nav(1)} aria-label="Forward" title="Forward"><Icon.ChevronRight /></button>
        </div>
        <Link to="/" className="wordmark" aria-label="Nimbus home">
          <NimbusLogo size={26} decorative />
          <span>Nimbus</span>
        </Link>
        <nav className="nav-links" aria-label="Main">
          {NAV.map((n) => (
            <NavLink key={n.to} to={n.to} end={n.end} className={({ isActive }) => `nav-link${isActive ? ' active' : ''}`}>
              {n.label}
            </NavLink>
          ))}
        </nav>
      </div>
      <div className="topnav-end">
        <Link to="/search" className={`search-trigger${loc.pathname === '/search' ? ' active' : ''}`} aria-keyshortcuts="Control+K" title="Search (Ctrl K)">
          <Icon.Search />
          <span className="kbd">Ctrl K</span>
          <span className="sr-only">Search</span>
        </Link>
        <Notifications />
        <AccountMenu />
      </div>
    </header>
  )
})

const Footer = memo(function Footer() {
  return (
    <footer className="footer">
      <div className="footer-brand">
        <NimbusLogo size={20} decorative />
        <span>Nimbus</span>
        <span className="faint">Build {__NIMBUS_BUILD__}</span>
      </div>
      <nav className="footer-links" aria-label="Footer">
        <Link to="/discover">Discover</Link>
        <Link to="/library">Library</Link>
        <Link to="/addons">Add-ons</Link>
        <Link to="/settings">Settings</Link>
        <Link to="/settings?tab=about">Help</Link>
      </nav>
      <p className="footer-note">Your library and progress stay on this device.</p>
    </footer>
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
      <Route path="/addons" element={<SettingsPage section="addons" />} />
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
  const { active } = useProfiles()
  useLayoutEffect(() => setListsProfile(active?.id), [active?.id])
  // Embedded video (Windows): the player takes over the whole window and the
  // page goes transparent so the video underneath shows through.
  const videoMode = loc.pathname === '/player' && !!engine.data?.embedded && !!np
  useEffect(() => {
    document.documentElement.classList.toggle('video-mode', videoMode)
    // Not left behind if the shell is torn down (a profile switch remounts it) while video mode is on.
    return () => document.documentElement.classList.remove('video-mode')
  }, [videoMode])

  // Ctrl+K opens the full-screen Search page from anywhere (or jumps back to its field).
  const nav = useNavigate()
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || e.key.toLowerCase() !== 'k') return
      e.preventDefault()
      if (location.hash.startsWith('#/search')) document.getElementById('search-input')?.focus()
      else nav('/search')
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [nav])

  // When playback ends (or the player window is closed) while the Player page
  // is open, return to the title that was playing.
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
  if (videoMode) {
    // The media keys and the command palette keep working over the video.
    return (
      <>
        <VideoOverlay />
        <MediaKeyBridge />
        <CommandPalette />
      </>
    )
  }
  const bleed = fullBleed(loc.pathname)
  const showFooter = loc.pathname !== '/player' && loc.pathname !== '/search'
  return (
    <div className="shell">
      <SkipLink target="content" />
      <div ref={content} id="content" tabIndex={-1} className={`content${bleed ? ' bleed' : ''}${loc.pathname === '/' ? ' home' : ''}`}>
        <TopNav />
        <main className="page">
          <RouteBoundary resetKey={loc.pathname}>
            <RoutesView />
          </RouteBoundary>
        </main>
        {showFooter && <Footer />}
      </div>
      {loc.pathname !== '/player' && <NowPlayingBar />}
      <MediaKeyBridge />
      <CommandPalette />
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
