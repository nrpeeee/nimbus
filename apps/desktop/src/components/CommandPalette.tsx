import { Suspense, lazy, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { api } from '../services/api'
import { isLiveType, titleHref, typeLabel } from '../services/format'
import type { MediaSummary, MediaType, PlayerSnapshot, ProviderInfo } from '../services/types'
import { castNow, tvPlaying } from '../features/player/cast'
import { stopPlayback, togglePause } from '../features/player/controls'
import { addTitles, findTitles, matchScore } from '../services/titleIndex'
import { usePlaybackSession } from '../app/state'
import { useKiosk } from '../app/kiosk'
import { useProfiles } from '../app/profiles'
import { useFocusTrap } from './a11y'
import { Kbd } from './controls'
import { Art, Spinner } from './ui'
import { SEGMENT, SEGMENT_IDLE, SEGMENT_ON } from './glass'
import {
  AlertTriangle, Bookmark, ChevronRight, Compass, History, Home, Pause, Play, Puzzle, Radio, Search, Settings, Square, UserRound, X,
} from 'lucide-react'

const ICON = 'h-4 w-4'

type Filter = 'all' | 'movie' | 'series' | 'live' | 'extension'
const FILTERS: { f: Filter; label: string }[] = [
  { f: 'all', label: 'All' },
  { f: 'movie', label: 'Movies' },
  { f: 'series', label: 'Series' },
  { f: 'live', label: 'Live' },
  { f: 'extension', label: 'Extensions' },
]
const matchesFilter = (t: MediaType, f: Filter) => f === 'all' || (f === 'live' ? isLiveType(t) : t === f)

const ReportDialog = lazy(() => import('../app/ReportDialog').then((m) => ({ default: m.ReportDialog })))

/** Open the palette from anywhere (the search pill in the header uses this). */
export const openPalette = () => window.dispatchEvent(new Event('nimbus:palette'))

interface Item {
  id: string
  group: string
  label: string
  hint?: string
  icon?: ReactNode
  thumb?: MediaSummary
  /** Extra words the item answers to ("captions" finds Subtitles). */
  keywords?: string
  run: () => void
}

const SETTINGS_TABS: [id: string, label: string, keywords: string][] = [
  ['general', 'General', 'appearance interface size high contrast accessibility appliance kiosk discord'],
  ['profiles', 'Profiles', 'profile pin who is watching'],
  ['playback', 'Playback', 'autoplay next episode watched quick play switch sources refresh rate'],
  ['quality', 'Quality', 'resolution codec hdr atmos surround bitrate picture tone mapping deinterlace sources'],
  ['audio', 'Audio', 'sound language downmix stereo device output leveling passthrough'],
  ['subtitles', 'Subtitles', 'captions language font size color outline delay add-on subtitles'],
  ['torrents', 'Torrents', 'torrent speed cache budget vpn adapter binding'],
  ['devices', 'Devices & sync', 'sync account sign in vault connect pairing'],
  ['advanced', 'Advanced', 'decoder hardware renderer graphics api buffer timeout allowed local hosts statistics'],
  ['about', 'About', 'version update report crash diagnostics logs'],
]

function titleItem(m: MediaSummary, group: string, go: (to: string) => void, hint?: string): Item {
  return {
    id: `t:${m.mediaType}/${m.id}`,
    group,
    label: m.name,
    hint: hint ?? [typeLabel(m.mediaType), m.releaseInfo, m.genres.slice(0, 2).join(', ')].filter(Boolean).join(' · '),
    thumb: m,
    run: () => go(titleHref(m.mediaType, m.id, m.providerId)),
  }
}

/**
 * Ctrl+K: one box for everything. Finds titles (instantly from what the app has already shown, then from the add-ons),
 * pages, settings sections and actions such as play/pause or switching profile. Arrow keys move, Enter runs, Escape
 * closes; the first row with a query is always "search all add-ons", so Enter behaves like the old search box.
 */
export function CommandPalette() {
  const [open, setOpen] = useState(false)
  const [reportOpen, setReportOpen] = useState(false)
  useEffect(() => {
    const show = () => setOpen(true)
    const onKey = (e: globalThis.KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setOpen((o) => !o)
      }
    }
    window.addEventListener('nimbus:palette', show)
    window.addEventListener('keydown', onKey)
    return () => {
      window.removeEventListener('nimbus:palette', show)
      window.removeEventListener('keydown', onKey)
    }
  }, [])
  return (
    <>
      {open && <Palette onClose={() => setOpen(false)} onReport={() => setReportOpen(true)} />}
      {reportOpen && (
        <Suspense fallback={null}>
          <ReportDialog onClose={() => setReportOpen(false)} />
        </Suspense>
      )}
    </>
  )
}

function Palette({ onClose, onReport }: { onClose: () => void; onReport: () => void }) {
  const nav = useNavigate()
  const { nowPlaying, state: playState } = usePlaybackSession()
  const { view: profiles, openPicker } = useProfiles()
  const kiosk = useKiosk()
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState<Filter>('all')
  // The highlighted row by id, so results arriving late don't move the highlight to a different row.
  const [activeId, setActiveId] = useState<string | null>(null)
  const panel = useRef<HTMLDivElement>(null)
  useFocusTrap(panel)

  const go = (to: string) => {
    onClose()
    nav(to)
  }

  // What the library holds is local and quick: load it once, for "continue" suggestions and the title index.
  const [continuing, setContinuing] = useState<MediaSummary[]>([])
  useEffect(() => {
    api
      .library()
      .then((lib) => {
        addTitles(lib.continueWatching.map((e) => e.summary))
        addTitles(lib.favorites)
        addTitles(lib.history.map((e) => e.summary))
        setContinuing(lib.continueWatching.slice(0, 4).map((e) => e.summary))
      })
      .catch(() => {})
  }, [])

  // Offered again before anything is typed.
  const [recent, setRecent] = useState<string[]>([])
  useEffect(() => {
    api.searchHistory().then(setRecent).catch(() => {})
  }, [])

  // Installed add-ons, for the Extensions filter and to know whether Live applies.
  const [providers, setProviders] = useState<ProviderInfo[]>([])
  useEffect(() => {
    api.providers().then(setProviders).catch(() => {})
  }, [])
  const hasLive = providers.some((p) => p.enabled && !p.problem && p.manifest.types.some(isLiveType))
  const filters = FILTERS.filter((x) => x.f !== 'live' || hasLive)

  // Asking the add-ons is slow and costs requests: wait until typing pauses.
  const [remote, setRemote] = useState<{ q: string; items: MediaSummary[]; loading: boolean }>({ q: '', items: [], loading: false })
  useEffect(() => {
    const query = q.trim()
    if (query.length < 2) return setRemote({ q: query, items: [], loading: false })
    setRemote((r) => ({ ...r, loading: true }))
    let live = true
    const t = window.setTimeout(() => {
      api
        .search(query)
        .then((groups) => {
          if (!live) return
          // Not added to the title index: "Titles" stays what the app has actually shown, so the two groups never blur.
          const items = groups.flatMap((g) => g.items)
          setRemote({ q: query, items, loading: false })
        })
        .catch(() => live && setRemote({ q: query, items: [], loading: false }))
    }, 350)
    return () => {
      live = false
      window.clearTimeout(t)
    }
  }, [q.trim()])

  const playing = !!nowPlaying && !!playState

  const commands: Item[] = useMemo(() => {
    const list: Item[] = [
      { id: 'go:home', group: 'Go to', label: 'Home', icon: <Home className={ICON} aria-hidden="true" />, run: () => go('/') },
      { id: 'go:discover', group: 'Go to', label: 'Discover', icon: <Compass className={ICON} aria-hidden="true" />, keywords: 'browse catalogs genres', run: () => go('/discover') },
      ...(hasLive ? [{ id: 'go:live', group: 'Go to', label: 'Live', icon: <Radio className={ICON} aria-hidden="true" />, keywords: 'channels tv broadcast', run: () => go('/live') }] : []),
      { id: 'go:library', group: 'Go to', label: 'Library', icon: <Bookmark className={ICON} aria-hidden="true" />, keywords: 'saved favorites history continue', run: () => go('/library') },
      { id: 'go:addons', group: 'Go to', label: 'Extensions', icon: <Puzzle className={ICON} aria-hidden="true" />, keywords: 'add-ons addons providers sources plugins', run: () => go('/addons') },
      { id: 'go:settings', group: 'Go to', label: 'Settings', icon: <Settings className={ICON} aria-hidden="true" />, keywords: 'preferences options', run: () => go('/settings') },
    ]
    if (playing) list.push({ id: 'go:player', group: 'Go to', label: 'Player', icon: <Play className={ICON} aria-hidden="true" />, hint: nowPlaying?.summary.name, run: () => go('/player') })
    for (const [id, label, keywords] of SETTINGS_TABS) {
      list.push({ id: `set:${id}`, group: 'Settings', label: `Settings: ${label}`, icon: <Settings className={ICON} aria-hidden="true" />, keywords, run: () => go(id === 'general' ? '/settings' : `/settings?tab=${id}`) })
    }
    if (kiosk.enabled) {
      list.push({
        id: 'set:system',
        group: 'Settings',
        label: 'Settings: System',
        icon: <Settings className={ICON} aria-hidden="true" />,
        keywords: 'wifi bluetooth brightness volume audio power sleep restart shutdown kiosk pin lock',
        run: () => go('/settings?tab=system'),
      })
    }
    if (playing) {
      const tv = castNow()
      const paused = tv ? !tvPlaying(tv) : playState === 'paused'
      list.push({
        id: 'act:pause',
        group: 'Actions',
        label: paused ? 'Resume playback' : 'Pause playback',
        icon: paused ? <Play className={ICON} aria-hidden="true" /> : <Pause className={ICON} aria-hidden="true" />,
        keywords: 'play pause',
        run: () => {
          onClose()
          ;togglePause({ state: paused ? 'paused' : 'playing' } as PlayerSnapshot).catch(() => {})
        },
      })
      list.push({ id: 'act:stop', group: 'Actions', label: 'Stop playback', icon: <Square className={ICON} aria-hidden="true" />, run: () => (onClose(), stopPlayback().catch(() => {})) })
    }
    list.push({ id: 'act:addon', group: 'Actions', label: 'Add an extension', icon: <Puzzle className={ICON} aria-hidden="true" />, keywords: 'add-on addon install manifest url provider', run: () => go('/addons') })
    if (profiles && profiles.profiles.length > 1) {
      list.push({ id: 'act:profile', group: 'Actions', label: 'Switch profile', icon: <UserRound className={ICON} aria-hidden="true" />, keywords: 'user account who', run: () => (onClose(), openPicker()) })
    }
    list.push({ id: 'act:report', group: 'Actions', label: 'Report a problem…', icon: <AlertTriangle className={ICON} aria-hidden="true" />, keywords: 'bug diagnostics crash log', run: () => (onClose(), onReport()) })
    return list
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing, playState, nowPlaying, profiles, hasLive, kiosk.enabled])

  const items: Item[] = useMemo(() => {
    const query = q.trim()
    if (filter === 'extension') {
      return providers
        .filter((p) => !query || matchScore(p.manifest.name, query) >= 0 || matchScore(p.manifest.id, query) >= 0)
        .map((p) => ({
          id: `x:${p.manifestUrl}`,
          group: 'Extensions',
          label: p.manifest.name,
          hint: `${p.manifest.id} · v${p.manifest.version} · ${p.enabled ? 'Enabled' : 'Disabled'}`,
          icon: <Puzzle className={ICON} aria-hidden="true" />,
          run: () => go('/addons'),
        }))
    }
    if (filter !== 'all') {
      if (!query) return continuing.filter((m) => matchesFilter(m.mediaType, filter)).map((m) => titleItem(m, 'Continue watching', go))
      const local = findTitles(query, 30).filter((m) => matchesFilter(m.mediaType, filter)).slice(0, 8)
      const seen = new Set(local.map((m) => `${m.mediaType}/${m.id}`))
      const fromAddons = remote.q === query ? remote.items.filter((m) => matchesFilter(m.mediaType, filter) && !seen.has(`${m.mediaType}/${m.id}`) && matchScore(m.name, query) >= 0).slice(0, 8) : []
      return [
        { id: 'search', group: '', label: `Search all extensions for “${query}”`, icon: <Search className={ICON} aria-hidden="true" />, run: () => go(`/search?q=${encodeURIComponent(query)}`) },
        ...local.map((m) => titleItem(m, 'Titles', go)),
        ...fromAddons.map((m) => titleItem(m, 'From your extensions', go)),
      ]
    }
    if (!query) {
      return [
        ...continuing.map((m) => titleItem(m, 'Continue watching', go)),
        ...recent.slice(0, 5).map((r): Item => ({
          id: `r:${r}`,
          group: 'Recent searches',
          label: r,
          icon: <History className={ICON} aria-hidden="true" />,
          run: () => go(`/search?q=${encodeURIComponent(r)}`),
        })),
        ...(recent.length > 0
          ? [{
              id: 'act:forget',
              group: 'Recent searches',
              label: 'Clear recent searches',
              icon: <X className={ICON} aria-hidden="true" />,
              run: () => {
                setRecent([])
                api.removeSearch(null).catch(() => {})
              },
            }]
          : []),
        ...commands.filter((c) => c.group === 'Go to' || c.group === 'Actions'),
      ]
    }
    const local = findTitles(query, 6)
    const seen = new Set(local.map((m) => `${m.mediaType}/${m.id}`))
    const fromAddons = remote.q === query ? remote.items.filter((m) => !seen.has(`${m.mediaType}/${m.id}`) && matchScore(m.name, query) >= 0).slice(0, 6) : []
    // "Settings: Subtitles" matches "subt" on a word start; settings words like "captions" only via keywords, lower.
    const label = (c: Item) => Math.max(matchScore(c.label, query), matchScore(c.label.replace(/^Settings: /, ''), query))
    const ranked = commands
      .map((c) => ({ c, label: label(c), s: Math.max(label(c), c.keywords ? matchScore(c.keywords, query) - 300 : -1) }))
      .filter((x) => x.s >= 0)
      .sort((a, b) => b.s - a.s)
      .slice(0, 6)
    // A command whose name starts with what was typed ("subt", "lib", "pause") is almost certainly what is wanted, so
    // it goes first and Enter runs it, unless a title matches as well (then searching stays the safe first choice).
    const bestTitle = local[0] ? matchScore(local[0].name, query) : -1
    const strong = ranked.filter((x) => x.label >= 700 && x.label > bestTitle).slice(0, 2).map((x) => ({ ...x.c, group: 'Best match' }))
    const rest = ranked.filter((x) => !strong.some((st) => st.id === x.c.id)).map((x) => x.c)
    return [
      ...strong,
      { id: 'search', group: strong.length ? 'Search' : '', label: `Search all extensions for “${query}”`, icon: <Search className={ICON} aria-hidden="true" />, run: () => go(`/search?q=${encodeURIComponent(query)}`) },
      ...local.map((m) => titleItem(m, 'Titles', go)),
      ...fromAddons.map((m) => titleItem(m, 'From your extensions', go)),
      ...rest,
    ]
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [q, filter, continuing, recent, remote, commands, providers])

  useEffect(() => setActiveId(null), [q.trim(), filter])
  const current = Math.max(0, items.findIndex((x) => x.id === activeId))
  const setActive = (i: number) => setActiveId(items[i]?.id ?? null)
  useEffect(() => {
    document.getElementById(`pal-${current}`)?.scrollIntoView({ block: 'nearest' })
  }, [current])

  const onKey = (e: KeyboardEvent) => {
    // Keys that confirm or cancel an IME candidate (Enter, Escape, arrows) are not commands.
    if (e.nativeEvent.isComposing || e.keyCode === 229) return
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const n = items.length
      if (n) setActive((current + (e.key === 'ArrowDown' ? 1 : -1) + n) % n)
    } else if (e.key === 'Home' && e.ctrlKey) {
      e.preventDefault()
      setActive(0)
    } else if (e.key === 'End' && e.ctrlKey) {
      e.preventDefault()
      setActive(items.length - 1)
    } else if (e.key === 'Enter') {
      // Enter on a filter chip or the close button presses that button.
      if (e.target instanceof HTMLButtonElement) return
      e.preventDefault()
      items[current]?.run()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      onClose()
    }
  }

  const searching = remote.loading && q.trim().length >= 2 && filter !== 'extension'
  // Neighbouring rows of one group share a labelled `group`, which is how a listbox announces its headings.
  const groups: { name: string; rows: { it: Item; i: number }[] }[] = []
  items.forEach((it, i) => {
    const last = groups[groups.length - 1]
    if (last && last.name === it.group) last.rows.push({ it, i })
    else groups.push({ name: it.group, rows: [{ it, i }] })
  })
  return (
    <div
      data-overlay
      className="fixed inset-0 z-[60] flex items-start justify-center bg-black/75 px-4 pt-[max(3rem,10vh)] backdrop-blur-[2px] animate-fade"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-label="Command search"
        onKeyDown={onKey}
        className="w-full max-w-2xl overflow-hidden rounded-[14px] shadow-float nimbus-glass-elevated animate-pop"
      >
        <div className="flex items-center gap-3 border-b border-white/[0.08] px-4 py-2">
          <Search className="h-4 w-4 shrink-0 text-muted" aria-hidden="true" />
          <input
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={filter === 'extension' ? 'Search installed extensions' : 'Search titles, pages and settings'}
            aria-label="Search titles, pages, settings, actions and extensions"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-list"
            aria-activedescendant={items.length ? `pal-${current}` : undefined}
            aria-autocomplete="list"
            maxLength={200}
            spellCheck={false}
            className="w-full bg-transparent text-sm text-pearl placeholder:text-muted focus:outline-none"
          />
          {searching && <Spinner small />}
          <button
            type="button"
            onClick={onClose}
            aria-label="Close search"
            className="flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl nimbus-focus"
          >
            <X className={ICON} aria-hidden="true" />
          </button>
        </div>

        <div className="flex items-center justify-between gap-3 border-b border-white/[0.06] px-4 py-2">
          <div role="group" aria-label="Show" className="flex items-center gap-1.5 overflow-x-auto no-scrollbar">
            {filters.map((x) => (
              <button
                key={x.f}
                type="button"
                aria-pressed={filter === x.f}
                onClick={() => setFilter(x.f)}
                className={`${SEGMENT} ${filter === x.f ? SEGMENT_ON : SEGMENT_IDLE}`}
              >
                {x.label}
              </button>
            ))}
          </div>
          <span className="hidden shrink-0 items-center gap-1.5 text-[11px] text-muted sm:inline-flex" aria-hidden="true">
            <Kbd>↑↓</Kbd> move
            <span className="text-white/25">·</span>
            <Kbd>Enter</Kbd> open
            <span className="text-white/25">·</span>
            <Kbd>Esc</Kbd> close
          </span>
        </div>

        <ul id="palette-list" role="listbox" aria-label="Results" className="max-h-[52vh] space-y-2 overflow-y-auto p-2">
          {groups.map((g, n) => (
            <li key={`${g.name}-${g.rows[0]?.it.id}`} role={g.name ? 'group' : 'presentation'} aria-labelledby={g.name ? `pal-group-${n}` : undefined} className="space-y-0.5">
              {g.name && (
                <div id={`pal-group-${n}`} role="presentation" className="px-2 pb-1 pt-1 text-xs text-muted">
                  {g.name}
                </div>
              )}
              {g.rows.map(({ it, i }) => {
                const on = i === current
                return (
                <div
                  key={it.id}
                  id={`pal-${i}`}
                  role="option"
                  aria-selected={on}
                  onMouseMove={() => !on && setActive(i)}
                  onClick={() => it.run()}
                  className={`flex w-full cursor-pointer items-center gap-3 rounded-lg px-2 py-1.5 text-left transition-colors ${
                    on ? 'bg-active' : 'hover:bg-white/[0.05]'
                  }`}
                >
                  {it.thumb ? (
                    <span className="relative aspect-video w-12 shrink-0 overflow-hidden rounded-lg border border-white/[0.08]">
                      <Art src={it.thumb.poster} alt="" fallback="" seed={`${it.thumb.mediaType}/${it.thumb.id}`} position="object-[50%_22%]" />
                    </span>
                  ) : (
                    <span
                      className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border transition-colors ${
                        on ? 'border-white/15 bg-white/[0.08] text-pearl' : 'border-white/[0.06] bg-white/[0.04] text-muted'
                      }`}
                    >
                      {it.icon}
                    </span>
                  )}
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-medium text-pearl">{it.label}</span>
                    {it.hint && <span className={`block truncate text-xs tabular-nums ${on ? 'text-mist' : 'text-muted'}`}>{it.hint}</span>}
                  </span>
                  {it.thumb && isLiveType(it.thumb.mediaType) && <Radio className="h-4 w-4 shrink-0 text-live" aria-hidden="true" />}
                  {on && <ChevronRight className="h-4 w-4 shrink-0 text-muted" aria-hidden="true" />}
                </div>
                )
              })}
            </li>
          ))}
          {items.length === 0 && (
            <li role="presentation" className="py-12 text-center">
              <p className="text-sm font-medium text-pearl">{q.trim() ? `No matches for “${q.trim()}”` : 'Nothing here yet'}</p>
              <p className="mt-1 text-xs text-muted">
                {filter === 'extension' ? 'Install extensions from the Extensions page' : 'Try another title, or switch the filter'}
              </p>
            </li>
          )}
        </ul>
        <span className="sr-only" role="status" aria-live="polite">
          {q.trim() ? (searching ? 'Searching' : `${items.length} ${items.length === 1 ? 'result' : 'results'}`) : ''}
        </span>
      </div>
    </div>
  )
}
