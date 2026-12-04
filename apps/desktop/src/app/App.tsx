import { Component, Suspense, lazy, memo, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { HashRouter, Link, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { SkipLink } from '../components/a11y'
import { AppProviders, useAsync, usePlaybackSession } from './state'
import { Avatar, ProfileGate, useProfiles } from './profiles'
import { api } from '../services/api'
import { Sidebar } from '../components/Sidebar'
import { TOPBAR_ACCOUNT, TOPBAR_BTN, TopBar } from '../components/TopBar'
import { BROWSE_ROUTES, SelectionProvider } from './selection'
import { BrowsePage } from '../features/browse/BrowsePage'
import { InspectorDrawer } from '../features/browse/InspectorDrawer'
import { HeroBackdrop } from '../features/browse/HeroBackdrop'
import { CommandPalette } from '../components/CommandPalette'
import { Popover } from '../components/Popover'
import { useSpatialNav } from './spatialNav'
import { episodeLabel, fmtTime, timeAgo, titleHref } from '../services/format'
import { getDetails, useDetails } from '../services/detailsCache'
import { setListsProfile } from '../services/userLists'
import type { MediaSummary } from '../services/types'
import * as Icon from '../components/Icons'
import { Art } from '../components/ui'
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
const loadWatching = () => import('../features/watching/WatchingPage')
const DiscoverPage = lazy(() => loadDiscover().then((m) => ({ default: m.DiscoverPage })))
const LibraryPage = lazy(() => loadLibrary().then((m) => ({ default: m.LibraryPage })))
const WatchingPage = lazy(() => loadWatching().then((m) => ({ default: m.WatchingPage })))
const SettingsPage = lazy(() => loadSettings().then((m) => ({ default: m.SettingsPage })))

function prefetchPages() {
  const run = () => [loadDiscover, loadLibrary, loadWatching, loadSettings].forEach((load) => load().catch(() => {}))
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

/**
 * What the bell lists, built from real library data: new episodes (released in the last month) of series you save or
 * watch, then titles you left part-way. Computed once the app is idle.
 */
interface Notice { key: string; kind: 'New episode' | 'Continue watching'; title: MediaSummary; line: string; image?: string | null; at: string }
const NEW_WINDOW_MS = 30 * 24 * 3600_000

function useNotices() {
  const [items, setItems] = useState<Notice[] | null>(null)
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
        const fresh = await Promise.all(
          series.map(async (m): Promise<Notice[]> => {
            try {
              const v = await getDetails(m)
              return v.details.videos
                .filter((x) => {
                  const t = x.released ? Date.parse(x.released) : NaN
                  return Number.isFinite(t) && t <= now && now - t < NEW_WINDOW_MS
                })
                .map((x) => ({
                  key: `ep:${m.id}:${x.id}`,
                  kind: 'New episode' as const,
                  title: m,
                  line: [episodeLabel(x.season, x.episode), x.title].filter(Boolean).join(' · '),
                  image: x.thumbnail ?? v.details.background,
                  at: x.released!,
                }))
            } catch {
              return []
            }
          }),
        )
        const cont: Notice[] = lib.continueWatching.slice(0, 6).map((e) => ({
          key: `cw:${e.summary.id}`,
          kind: 'Continue watching',
          title: e.summary,
          line: e.progress.durationMs > 0 ? `${fmtTime(Math.max(0, e.progress.durationMs - e.progress.positionMs))} left` : (e.videoTitle ?? ''),
          image: null,
          at: e.progress.updatedAt,
        }))
        if (live) setItems([...fresh.flat(), ...cont].sort((a, b) => b.at.localeCompare(a.at)))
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

/** A wide thumbnail for a notice: the episode still, else the title's backdrop, else its poster. */
function NoticeThumb({ n }: { n: Notice }) {
  const details = useDetails(n.image ? null : n.title)
  const src = n.image ?? details.data?.details.background ?? n.title.poster
  return <span className="notif-thumb"><Art src={src} alt="" fallback="" /></span>
}

function Notifications() {
  const items = useNotices()
  const [all, setAll] = useState(false)
  const fresh = items?.filter((n) => n.kind === 'New episode').length ?? 0
  const shown = all ? items ?? [] : (items ?? []).slice(0, 5)
  return (
    <Popover label="Notifications" badge={fresh} className="notif-pop" triggerClass={TOPBAR_BTN} trigger={<Icon.Bell className="h-[18px] w-[18px]" />}>
      {(close) => (
        <>
          <div className="pop-head"><h2>Notifications</h2>{fresh > 0 && <span className="pop-head-note">{fresh} new episode{fresh > 1 ? 's' : ''}</span>}</div>
          {items === null && <div className="pop-note">Checking your library…</div>}
          {items?.length === 0 && <div className="pop-note">You're all caught up. New episodes of shows you save or watch appear here.</div>}
          {shown.length > 0 && (
            <ul className="pop-list">
              {shown.map((n) => (
                <li key={n.key}>
                  <Link className="notif" to={titleHref(n.title.mediaType, n.title.id, n.title.providerId)} onClick={close}>
                    <NoticeThumb n={n} />
                    <span className="grow">
                      <span className={`notif-kind${n.kind === 'New episode' ? ' new' : ''}`}>{n.kind === 'New episode' ? <Icon.Sparkle /> : <Icon.Clock />}{n.kind}</span>
                      <span className="notif-name">{n.title.name}</span>
                      <span className="notif-meta">{[n.line, timeAgo(n.at)].filter(Boolean).join(' · ')}</span>
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          )}
          {items && items.length > 5 && (
            <button className="pop-foot" onClick={() => setAll((v) => !v)}>{all ? 'Show fewer' : 'View all notifications'}</button>
          )}
        </>
      )}
    </Popover>
  )
}

function AccountMenu() {
  const { view, active, openPicker } = useProfiles()
  return (
    <Popover
      label="Account and settings"
      className="account-pop"
      triggerClass={TOPBAR_ACCOUNT}
      trigger={
        <>
          {active ? <Avatar profile={active} size={30} /> : <span className="flex h-[30px] w-[30px] items-center justify-center rounded-full border border-hairline-strong bg-ink/[0.07]"><Icon.User className="h-4 w-4" /></span>}
          <Icon.ChevronDown className="h-3.5 w-3.5 text-muted" />
        </>
      }
    >
      {(close) => (
        <nav className="pop-menu" aria-label="Account">
          {active && (
            <div className="account-head">
              <Avatar profile={active} size={40} />
              <span className="grow">
                <span className="account-name block truncate">{active.name}</span>
                <span className="block text-[11.5px] font-medium text-muted">{active.isDefault ? 'Main profile' : 'Profile'}</span>
              </span>
            </div>
          )}
          <Link className="pop-row" to="/settings" onClick={close}><Icon.Gear /><span className="grow">Account & settings</span></Link>
          <Link className="pop-row" to="/watching" onClick={close}><Icon.Clock /><span className="grow">Watching history</span></Link>
          <Link className="pop-row" to="/settings?tab=about" onClick={close}><Icon.Help /><span className="grow">Help</span></Link>
          <div className="pop-sep" role="separator" />
          <button type="button" className="pop-row" onClick={() => (close(), openPicker())}>
            <Icon.LogOut />
            <span className="grow">Switch Profile</span>
            {view && (
              <span className="flex items-center" aria-hidden="true">
                {view.profiles.slice(0, 4).map((p, i) => (
                  <span key={p.id} className={`rounded-full ring-2 ring-[#12141D] ${i ? '-ml-2' : ''}`}><Avatar profile={p} size={22} /></span>
                ))}
              </span>
            )}
          </button>
        </nav>
      )}
    </Popover>
  )
}

/** Pages whose artwork runs edge to edge under the bar. */
const fullBleed = (path: string) => path === '/' || path === '/player' || path.startsWith('/title/')

// Pages don't depend on the player: keep them out of the re-render that every position update (about twice a
// second while playing) triggers here.
const RoutesView = memo(function RoutesView() {
  useEffect(prefetchPages, [])
  return (
    <Suspense fallback={<Loading />}>
    <Routes>
      <Route path="/" element={<BrowsePage kind="auto" home />} />
      <Route path="/rows" element={<HomePage />} />
      <Route path="/discover" element={<DiscoverPage />} />
      <Route path="/series" element={<BrowsePage kind="series" />} />
      <Route path="/movies" element={<BrowsePage kind="movie" />} />
      <Route path="/search" element={<SearchPage />} />
      <Route path="/title/:type/:id" element={<DetailsPage />} />
      <Route path="/library" element={<LibraryPage />} />
      <Route path="/watching" element={<WatchingPage />} />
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

  const nav = useNavigate()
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
  const browse = BROWSE_ROUTES.has(loc.pathname)
  const bleed = fullBleed(loc.pathname)
  return (
    <div className="shell flex">
      <SkipLink target="content" />
      <Sidebar />
      <div className="relative flex min-w-0 flex-1">
        {browse && <><HeroBackdrop /><div className="ambient-glow" aria-hidden="true" /></>}
        <TopBar bell={<Notifications />} account={<AccountMenu />} />
        <div className="relative min-w-0 flex-1">
          <div
            ref={content}
            id="content"
            tabIndex={-1}
            className={`content${bleed && !browse ? ' bleed' : ''}${loc.pathname === '/' && !browse ? ' home' : ''}${browse ? ' z-10 bg-transparent px-5 pb-6 sm:px-7' : ''}`}
          >
            <main className="page">
              <RouteBoundary resetKey={loc.pathname}>
                <RoutesView />
              </RouteBoundary>
            </main>
          </div>
          {loc.pathname !== '/player' && <NowPlayingBar />}
        </div>
        {browse && <InspectorDrawer />}
      </div>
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
          <SelectionProvider>
            <Shell />
          </SelectionProvider>
        </ProfileGate>
      </AppProviders>
    </HashRouter>
  )
}
