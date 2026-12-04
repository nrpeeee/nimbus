import { Suspense, lazy, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { Link2, Magnet, Play as PlayIcon, Puzzle as PuzzleIcon, Star } from 'lucide-react'
import { api, isAppError } from '../services/api'
import { detectInput, formatBytes, SLASH_COMMANDS, type SmartInput } from '../services/smartInput'
import { titleHref, typeLabel } from '../services/format'
import type { MediaSummary } from '../services/types'
import { addTitles, findTitles, matchScore } from '../services/titleIndex'
import { usePlayer, useSettings, useToast } from '../app/state'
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
  rating?: number | null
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
    rating: m.rating,
    run: () => go(titleHref(m.mediaType, m.id, m.providerId)),
  }
}

/**
 * Ctrl+K: one box for everything (a Raycast-style launcher). Finds titles (instantly from what the app has already shown, then from the add-ons),
 * pages, settings sections and actions such as play/pause or switching profile. Arrow keys move, Enter runs, Escape
 * closes; the first row with a query is always "search all add-ons", so Enter behaves like the old search box.
 */
export function CommandPalette() {
  const [open, setOpen] = useState(false)
  const [reportOpen, setReportOpen] = useState(false)
  useEffect(() => {
    const show = () => setOpen(true)
    const onKey = (e: globalThis.KeyboardEvent) => {
      // Ctrl+K (or Ctrl+Shift+P) opens and closes the launcher.
      const k = e.key.toLowerCase()
      if ((e.ctrlKey || e.metaKey) && !e.altKey && ((k === 'k' && !e.shiftKey) || (k === 'p' && e.shiftKey))) {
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
  const toast = useToast()
  const [q, setQ] = useState('')
  const [active, setActive] = useState(0)
  const [busy, setBusy] = useState(false)
  const parsed: SmartInput = useMemo(() => detectInput(q), [q])
  const ready = parsed.kind === 'magnet' || parsed.kind === 'stream' || parsed.kind === 'addon' ? parsed : null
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
    const query = parsed.kind === 'text' ? parsed.text : ''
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
  }, [parsed])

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

  const resume = () => {
    onClose()
    if (playing) return nav('/player')
    const m = continuing[0]
    if (!m) return nav('/watching')
    const href = titleHref(m.mediaType, m.id, m.providerId)
    nav(`${href}${href.includes('?') ? '&' : '?'}play=1`)
  }
  const items: Item[] = useMemo(() => {
    const query = q.trim()
    if (ready) return []
    if (parsed.kind === 'slash') {
      const run: Record<string, () => void> = {
        home: () => go('/'), movies: () => go('/movies'), series: () => go('/series'), library: () => go('/library'),
        watching: () => go('/watching'), resume, addons: () => go('/addons'), settings: () => go('/settings'),
        search: () => go(parsed.arg ? `/search?q=${encodeURIComponent(parsed.arg)}` : '/search'),
        theme: () => commands.find((c) => c.id === 'act:theme')?.run(),
        profile: () => (onClose(), openPicker()),
      }
      const icons: Record<string, ReactNode> = { home: <Icon.Compass />, movies: <Icon.Library />, series: <Icon.Library />, library: <Icon.Library />, watching: <Icon.Play />, resume: <Icon.Play />, addons: <Icon.Puzzle />, settings: <Icon.Gear />, search: <Icon.Search />, theme: <Icon.Contrast />, profile: <Icon.User /> }
      return SLASH_COMMANDS
        .filter((c) => c.name.startsWith(parsed.name) || (parsed.name.length > 1 && (c.keywords ?? '').includes(parsed.name)))
        .map((c) => ({ id: `slash:${c.name}`, group: parsed.name ? '' : 'Commands', label: `/${c.name}`, hint: c.hint, icon: icons[c.name], run: run[c.name] ?? (() => {}) }))
    }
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
  }, [q, continuing, remote, commands, ready, parsed, playing])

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
      if (ready) void primary()
      else items[current]?.run()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      onClose()
    }
  }

  const primary = async () => {
    if (!ready || busy) return
    if (ready.kind === 'addon') return go(`/addons?url=${encodeURIComponent(ready.raw)}`)
    setBusy(true)
    try {
      await api.playDirect(ready.raw)
      onClose()
      nav('/player')
    } catch (e) {
      setBusy(false)
      toast('error', isAppError(e) && e.message ? `Could not start playback: ${e.message}` : 'Could not start playback')
    }
  }

  const searching = remote.loading && parsed.kind === 'text'
  let lastGroup: string | null = null
  return (
    <div className="palette-scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={panel} className="palette" role="dialog" aria-modal="true" aria-label="Command palette" onKeyDown={onKey}>
        <div className={`palette-input${ready ? ' morphed' : ''}`}>
          {ready?.kind === 'magnet' ? <Magnet className="palette-morph" /> : ready?.kind === 'stream' ? <Link2 className="palette-morph" /> : ready?.kind === 'addon' ? <PuzzleIcon className="palette-morph" /> : <Icon.Search />}
          <input
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search, paste a stream URL or magnet, or type /"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-list"
            aria-activedescendant={items.length ? `pal-${current}` : undefined}
            aria-autocomplete="list"
            maxLength={4000}
            spellCheck={false}
          />
          {ready && <span className="palette-chip">{ready.kind === 'magnet' ? 'Magnet link' : ready.kind === 'stream' ? 'Stream URL' : 'Add-on'}</span>}
          {searching ? <Spinner small /> : <span className="kbd">Esc</span>}
        </div>
        {ready && <ReadyCard src={ready} busy={busy} onPlay={() => void primary()} />}
        <ul id="palette-list" hidden={!!ready} className="palette-list" role="listbox" aria-label="Results">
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
                  {it.rating ? <span className="palette-rating num"><Star aria-hidden="true" />{it.rating.toFixed(1)}</span> : null}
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
          <span><span className="kbd">Enter</span> {ready ? (ready.kind === 'addon' ? 'install' : 'play') : 'open'}</span>
          <span><span className="kbd">/</span> commands</span>
          <span><span className="kbd">Ctrl K</span> close</span>
        </div>
      </div>
    </div>
  )
}

/** What a pasted stream address or magnet link turned out to be, with a one-click way to act on it. */
function ReadyCard({ src, busy, onPlay }: { src: Extract<SmartInput, { kind: 'magnet' | 'stream' | 'addon' }>; busy: boolean; onPlay: () => void }) {
  const isAddon = src.kind === 'addon'
  const title = src.kind === 'magnet' ? (src.name ?? 'Unnamed torrent') : src.kind === 'stream' ? (src.file ?? src.host) : src.host
  const facts: [string, string][] =
    src.kind === 'magnet'
      ? [['Source', 'Magnet'], ['Info hash', `${(src.hash ?? '').slice(0, 8)}…`], ['Trackers', String(src.trackers)], ...(src.size ? ([['Size', formatBytes(src.size)]] as [string, string][]) : [])]
      : src.kind === 'stream'
        ? [['Host', src.host], ['Format', src.ext ? src.ext.toUpperCase() : 'Unknown'], ['Connection', src.secure ? 'Secure (https)' : 'Not encrypted']]
        : [['Host', src.host], ['Type', 'Add-on manifest']]
  return (
    <div className="palette-ready" role="group" aria-label={isAddon ? 'Ready to install' : 'Ready to stream'}>
      <div className="palette-ready-art" aria-hidden="true">{src.kind === 'magnet' ? <Magnet /> : isAddon ? <PuzzleIcon /> : <PlayIcon />}</div>
      <div className="palette-ready-body">
        <p className="palette-ready-eyebrow"><span className="palette-ready-dot" aria-hidden="true" />{isAddon ? 'Ready to install' : 'Ready to stream'}</p>
        <h3 className="palette-ready-title">{title}</h3>
        {src.kind !== 'addon' && src.quality.length > 0 && <p className="palette-ready-tags">{src.quality.map((t) => <span key={t}>{t}</span>)}</p>}
        <dl className="palette-ready-facts">{facts.map(([k, v]) => <div key={k}><dt>{k}</dt><dd className="num">{v}</dd></div>)}</dl>
      </div>
      <button type="button" className="palette-ready-play" onClick={onPlay} disabled={busy}>
        {busy ? <Spinner small /> : isAddon ? <PuzzleIcon aria-hidden="true" /> : <PlayIcon aria-hidden="true" />}
        {isAddon ? 'Install' : 'Play'}
      </button>
    </div>
  )
}
