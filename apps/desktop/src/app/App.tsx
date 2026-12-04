import { Component, Suspense, lazy, memo, useEffect, useRef, type ReactNode } from 'react'
import { HashRouter, Route, Routes, useLocation, useNavigate, type Location } from 'react-router-dom'
import { SkipLink } from '../components/a11y'
import { AppProviders, useAsync, usePlaybackSession } from './state'
import { ProfileGate } from './profiles'
import { api } from '../services/api'
import { CommandPalette } from '../components/CommandPalette'
import { NavRail } from '../components/NavRail'
import { TopActions } from '../components/TopActions'
import { useSpatialNav } from './spatialNav'
import { titleHref } from '../services/format'
import { NowPlayingBar } from '../features/player/NowPlayingBar'
import { MediaKeyBridge } from '../features/player/MediaKeyBridge'
import { HomePage } from '../features/home/HomePage'
import { SearchPage } from '../features/search/SearchPage'
import { TitleModal } from '../features/details/TitleModal'
import { PlayerPage } from '../features/player/PlayerPage'
import { VideoOverlay } from '../features/player/VideoOverlay'
import { WindowFrame } from '../components/WindowControls'
import { Loading } from '../components/ui'

// The rail and the shell both want the engine info; ask the backend once.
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
const loadLive = () => import('../features/discover/LivePage')
const loadLibrary = () => import('../features/library/LibraryPage')
const loadAddons = () => import('../features/providers/AddonsPage')
const loadSettings = () => import('../features/settings/SettingsPage')
const DiscoverPage = lazy(() => loadDiscover().then((m) => ({ default: m.DiscoverPage })))
const LivePage = lazy(() => loadLive().then((m) => ({ default: m.LivePage })))
const LibraryPage = lazy(() => loadLibrary().then((m) => ({ default: m.LibraryPage })))
const AddonsPage = lazy(() => loadAddons().then((m) => ({ default: m.AddonsPage })))
const SettingsPage = lazy(() => loadSettings().then((m) => ({ default: m.SettingsPage })))

function prefetchPages() {
  const run = () => [loadDiscover, loadLive, loadLibrary, loadAddons, loadSettings].forEach((load) => load().catch(() => {}))
  if ('requestIdleCallback' in window) window.requestIdleCallback(run, { timeout: 4000 })
  else setTimeout(run, 1500)
}

/**
 * If a page throws while rendering, React unmounts the whole tree and leaves a blank window.
 * Catch it here so the rail and top actions keep working and the user can retry or navigate away.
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
      <div role="alert" className="mt-6 max-w-[560px] rounded-2xl p-8 nimbus-glass">
        <h1 className="font-display text-2xl font-bold text-pearl">This page hit a problem</h1>
        <p className="mb-5 mt-2 text-sm text-muted">{this.state.error.message || 'Something went wrong while drawing this page.'}</p>
        <button
          type="button"
          className="cursor-pointer rounded-xl bg-pearl px-4 py-2 text-sm font-semibold text-canvas transition-colors hover:bg-white nimbus-focus"
          onClick={() => this.setState({ error: null })}
        >
          Try again
        </button>
      </div>
    )
  }
}

// Pages don't depend on the player: keep them out of the re-render that every position update (about twice a
// second while playing) triggers here.
// `location` is the page to draw: while a title dialog is open it is the page underneath, and the pages read it as
// their own address (so Discover keeps its catalog while a title from it is open).
const RoutesView = memo(function RoutesView({ location }: { location: Location }) {
  useEffect(prefetchPages, [])
  return (
    <Suspense fallback={<Loading />}>
      <Routes location={location}>
        <Route path="/" element={<HomePage />} />
        <Route path="/discover" element={<DiscoverPage />} />
        <Route path="/live" element={<LivePage />} />
        <Route path="/search" element={<SearchPage />} />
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
  // A title opens as a dialog over the page it was opened from, which stays drawn (and scrolled) underneath. Opened
  // directly (a deep link, or returning from the player), it opens over Home.
  const titleOpen = loc.pathname.startsWith('/title/')
  const under = useRef<Location | null>(null)
  if (!titleOpen && loc.pathname !== '/player') under.current = loc
  const page: Location = titleOpen ? (under.current ?? { ...loc, pathname: '/', search: '', hash: '', state: null, key: 'home' }) : loc

  const content = useRef<HTMLDivElement>(null)
  useEffect(() => {
    content.current?.scrollTo({ top: 0 })
  }, [page.pathname])
  useSpatialNav()
  const home = page.pathname === '/'
  // Home and the player page run their artwork to the top, under the floating top actions.
  const overlayTop = home || page.pathname === '/player'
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
    <div className="relative h-full bg-canvas text-pearl">
      <SkipLink target="content" />
      <NavRail engine={engine.data} />
      <main className="flex h-full min-h-0 flex-col bg-canvas pl-[var(--rail-w)]">
        <div
          ref={content}
          id="content"
          tabIndex={-1}
          className={`relative min-h-0 flex-1 overflow-y-auto overflow-x-hidden scroll-smooth pb-28 focus:outline-none ${
            `pl-5 pr-5 lg:pr-10 ${page.pathname === '/player' ? 'pt-0' : 'pt-4'}`
          } ${home ? 'bg-[linear-gradient(180deg,var(--bg-tint)_0,var(--bg-tint)_660px,var(--color-canvas)_1200px)] bg-local' : ''}`}
        >
          <TopActions overlay={overlayTop} />
          <RouteBoundary resetKey={page.pathname}>
            <RoutesView location={page} />
          </RouteBoundary>
        </div>
        {titleOpen && (
          <RouteBoundary resetKey={loc.pathname + loc.search}>
            <Routes>
              <Route path="/title/:type/:id" element={<TitleModal />} />
            </Routes>
          </RouteBoundary>
        )}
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
        <WindowFrame />
        <ProfileGate>
          <Shell />
        </ProfileGate>
      </AppProviders>
    </HashRouter>
  )
}
