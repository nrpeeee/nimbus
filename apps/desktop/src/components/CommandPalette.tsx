import { Suspense, lazy, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { api } from '../services/api'
import { titleHref, typeLabel } from '../services/format'
import type { MediaSummary } from '../services/types'
import { addTitles, findTitles, matchScore } from '../services/titleIndex'
import { usePlayer, useSettings } from '../app/state'
import { useProfiles } from '../app/profiles'
import { togglePause } from '../features/player/controls'
import { useFocusTrap } from './a11y'
import { Art, Spinner } from './ui'
import * as Icon from './Icons'

const ReportDialog = lazy(() => import('../app/ReportDialog').then((m) => ({ default: m.ReportDialog })))

/** Open the palette from anywhere (Ctrl+Shift+P does the same). */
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
  ['general', 'General', 'theme appearance dark light profiles'],
  ['playback', 'Playback', 'quality resolution autoplay next episode watched quick play sources'],
  ['subtitles', 'Subtitles', 'captions font size color outline delay add-on subtitles'],
  ['audio', 'Audio', 'sound language downmix stereo device output leveling'],
  ['advanced', 'Advanced', 'decoder hardware renderer hdr tone mapping buffer cache timeout'],
  ['network', 'Sync & network', 'sync account sign in devices approved hosts'],
  ['about', 'About', 'version update report crash diagnostics logs'],
]

function titleItem(m: MediaSummary, group: string, go: (to: string) => void, hint?: string): Item {
  return {
    id: `t:${m.mediaType}/${m.id}`,
    group,
    label: m.name,
    hint: hint ?? [typeLabel(m.mediaType), m.releaseInfo].filter(Boolean).join(' · '),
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
      // Ctrl+K belongs to the Search page; the palette of pages, settings and actions is Ctrl+Shift+P.
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'p') {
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
  const { view: player } = usePlayer()
  const { settings, save } = useSettings()
  const { view: profiles, openPicker } = useProfiles()
  const [q, setQ] = useState('')
  const [active, setActive] = useState(0)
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
  }, [q])

  const snap = player?.snapshot
  const playing = !!player?.nowPlaying && !!snap

  const commands: Item[] = useMemo(() => {
    const list: Item[] = [
      { id: 'go:home', group: 'Go to', label: 'Home', icon: <Icon.Home />, run: () => go('/') },
      { id: 'go:discover', group: 'Go to', label: 'Discover', icon: <Icon.Compass />, keywords: 'browse catalogs genres', run: () => go('/discover') },
      { id: 'go:library', group: 'Go to', label: 'Library', icon: <Icon.Library />, keywords: 'saved favorites history continue', run: () => go('/library') },
      { id: 'go:addons', group: 'Go to', label: 'Add-ons', icon: <Icon.Puzzle />, keywords: 'providers sources plugins', run: () => go('/addons') },
      { id: 'go:settings', group: 'Go to', label: 'Settings', icon: <Icon.Gear />, keywords: 'preferences options', run: () => go('/settings') },
    ]
    if (playing) list.push({ id: 'go:player', group: 'Go to', label: 'Player', icon: <Icon.Play />, hint: player?.nowPlaying?.summary.name, run: () => go('/player') })
    for (const [id, label, keywords] of SETTINGS_TABS) {
      list.push({ id: `set:${id}`, group: 'Settings', label: `Settings: ${label}`, icon: <Icon.Gear />, keywords, run: () => go(id === 'general' ? '/settings' : `/settings?tab=${id}`) })
    }
    if (playing && snap) {
      list.push({
        id: 'act:pause',
        group: 'Actions',
        label: snap.state === 'paused' ? 'Resume playback' : 'Pause playback',
        icon: snap.state === 'paused' ? <Icon.Play /> : <Icon.Pause />,
        keywords: 'play pause',
        run: () => {
          onClose()
          togglePause(snap).catch(() => {})
        },
      })
      list.push({ id: 'act:stop', group: 'Actions', label: 'Stop playback', icon: <Icon.Stop />, run: () => (onClose(), api.stop().catch(() => {})) })
    }
    list.push({ id: 'act:addon', group: 'Actions', label: 'Add an add-on', icon: <Icon.Puzzle />, keywords: 'install manifest url provider', run: () => go('/addons') })
    if (settings) {
      const dark = document.documentElement.dataset.theme === 'dark'
      list.push({
        id: 'act:theme',
        group: 'Actions',
        label: dark ? 'Switch to light theme' : 'Switch to dark theme',
        icon: <Icon.Contrast />,
        keywords: 'appearance theme dark light mode',
        run: () => {
          onClose()
          save({ ...settings, theme: dark ? 'light' : 'dark' }).catch(() => {})
        },
      })
    }
    if (profiles && profiles.profiles.length > 1) {
      list.push({ id: 'act:profile', group: 'Actions', label: 'Switch profile', icon: <Icon.User />, keywords: 'user account who', run: () => (onClose(), openPicker()) })
    }
    list.push({ id: 'act:report', group: 'Actions', label: 'Report a problem…', icon: <Icon.Alert />, keywords: 'bug diagnostics crash log', run: () => (onClose(), onReport()) })
    return list
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing, snap?.state, settings, profiles])

  const items: Item[] = useMemo(() => {
    const query = q.trim()
    if (!query) {
      return [
        ...continuing.map((m) => titleItem(m, 'Continue watching', go)),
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
      { id: 'search', group: strong.length ? 'Search' : '', label: `Search all add-ons for “${query}”`, icon: <Icon.Search />, run: () => go(`/search?q=${encodeURIComponent(query)}`) },
      ...local.map((m) => titleItem(m, 'Titles', go)),
      ...fromAddons.map((m) => titleItem(m, 'From your add-ons', go)),
      ...rest,
    ]
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [q, continuing, remote, commands])

  useEffect(() => setActive(0), [q])
  const current = Math.min(active, Math.max(0, items.length - 1))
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
      e.preventDefault()
      items[current]?.run()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      onClose()
    }
  }

  const searching = remote.loading && q.trim().length >= 2
  let lastGroup: string | null = null
  return (
    <div className="palette-scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={panel} className="palette" role="dialog" aria-modal="true" aria-label="Command palette" onKeyDown={onKey}>
        <div className="palette-input">
          <Icon.Search />
          <input
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search titles, pages, settings and actions"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-list"
            aria-activedescendant={items.length ? `pal-${current}` : undefined}
            aria-autocomplete="list"
            maxLength={200}
            spellCheck={false}
          />
          {searching ? <Spinner small /> : <span className="kbd">Esc</span>}
        </div>
        <ul id="palette-list" className="palette-list" role="listbox" aria-label="Results">
          {items.map((it, i) => {
            const header = it.group && it.group !== lastGroup ? it.group : null
            lastGroup = it.group
            return (
              <li key={it.id} role="presentation">
                {header && <div className="palette-group" role="presentation">{header}</div>}
                <div
                  id={`pal-${i}`}
                  role="option"
                  aria-selected={i === current}
                  className={`palette-item${i === current ? ' on' : ''}`}
                  onMouseMove={() => i !== current && setActive(i)}
                  onClick={() => it.run()}
                >
                  {it.thumb ? (
                    <span className="palette-thumb"><Art src={it.thumb.poster} alt="" fallback="" /></span>
                  ) : (
                    <span className="palette-icon">{it.icon}</span>
                  )}
                  <span className="palette-label">{it.label}</span>
                  {it.hint && <span className="palette-hint">{it.hint}</span>}
                  {i === current && <Icon.ChevronRight className="palette-go" />}
                </div>
              </li>
            )
          })}
          {items.length === 0 && <li className="palette-empty" role="presentation">Nothing matches.</li>}
        </ul>
        <div className="palette-foot" aria-hidden="true">
          <span><span className="kbd">↑</span><span className="kbd">↓</span> move</span>
          <span><span className="kbd">Enter</span> open</span>
          <span><span className="kbd">Ctrl Shift P</span> close</span>
        </div>
      </div>
    </div>
  )
}
