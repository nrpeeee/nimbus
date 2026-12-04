import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { api } from '../../services/api'
import { useAsync } from '../../app/state'
import { artUrl } from '../../services/artwork'
import { addTitles, findTitles, matchScore } from '../../services/titleIndex'
import type { MediaSummary, SearchGroup } from '../../services/types'
import { isWide, SkeletonGrid } from '../../components/ui'
import { applyFilters, FilterBar, NO_FILTERS, type Filters } from '../../components/FilterBar'
import { Bento, PosterTile } from '../../components/Cards'
import * as Icon from '../../components/Icons'

/** Settings sections the search can jump to, with the words each answers to. */
const SETTINGS: [tab: string, label: string, keywords: string][] = [
  ['general', 'General', 'theme appearance dark light profiles interface size'],
  ['playback', 'Playback', 'quality resolution autoplay next episode watched quick play sources torrent'],
  ['subtitles', 'Subtitles', 'captions font size color outline delay'],
  ['audio', 'Audio', 'sound language downmix stereo device output leveling'],
  ['advanced', 'Advanced', 'decoder hardware renderer hdr tone mapping buffer cache timeout'],
  ['network', 'Sync & network', 'sync account sign in devices approved hosts'],
  ['about', 'About & help', 'version update report crash diagnostics logs help'],
]

const key = (m: MediaSummary) => `${m.mediaType}/${m.id}`
const dedupe = (xs: MediaSummary[]) => {
  const seen = new Set<string>()
  return xs.filter((m) => !seen.has(key(m)) && (seen.add(key(m)), true))
}

/** Results for a typed query: what Nimbus has already seen instantly, then every add-on catalog that searches. */
/** `refresh` changes when the Search button is pressed: ask again at once, without waiting for a typing pause. */
function useLiveSearch(q: string, refresh: number) {
  const [remote, setRemote] = useState<{ q: string; groups: SearchGroup[]; loading: boolean }>({ q: '', groups: [], loading: false })
  const lastRefresh = useRef(refresh)
  useEffect(() => {
    const forced = refresh !== lastRefresh.current
    lastRefresh.current = refresh
    if (q.length < 2) return setRemote({ q, groups: [], loading: false })
    setRemote((r) => ({ ...r, loading: true }))
    let live = true
    // Asking the add-ons is slow and costs requests: wait until typing pauses.
    const t = window.setTimeout(() => {
      api.search(q).then(
        (groups) => live && setRemote({ q, groups, loading: false }),
        () => live && setRemote({ q, groups: [], loading: false }),
      )
    }, forced ? 0 : 350)
    return () => {
      live = false
      window.clearTimeout(t)
    }
  }, [q, refresh])
  return remote
}

export function SearchPage() {
  const [params, setParams] = useSearchParams()
  const [filters, setFilters] = useState<Filters>(() => ({ ...NO_FILTERS, text: params.get('q') ?? '' }))
  const q = filters.text.trim()
  // The query lives in the address too, so Back from a title returns to these results.
  useEffect(() => {
    const t = window.setTimeout(() => setParams(q ? { q } : {}, { replace: true }), 300)
    return () => window.clearTimeout(t)
  }, [q, setParams])

  const [refresh, setRefresh] = useState(0)
  const remote = useLiveSearch(q, refresh)
  const providers = useAsync(() => api.providers().catch(() => []), [])
  const library = useAsync(() => api.library().catch(() => null), [])
  const home = useAsync(() => (q ? Promise.resolve(null) : api.home().catch(() => null)), [q === ''])
  useEffect(() => {
    if (library.data) addTitles([...library.data.continueWatching.map((e) => e.summary), ...library.data.favorites])
  }, [library.data])

  const results = useMemo(() => {
    if (!q) return null
    const local = findTitles(q, 12)
    const fromAddons = remote.q === q ? remote.groups.flatMap((g) => g.items) : []
    const all = applyFilters(dedupe([...local, ...fromAddons]), { ...filters, text: '' })
    const addons = (providers.data ?? [])
      .map((p) => ({ p, s: Math.max(matchScore(p.manifest.name, q), p.manifest.description ? matchScore(p.manifest.description, q) - 300 : -1) }))
      .filter((x) => x.s >= 0)
      .sort((a, b) => b.s - a.s)
      .map((x) => x.p)
    const settings = SETTINGS.map(([tab, label, kw]) => ({ tab, label, s: Math.max(matchScore(label, q), matchScore(kw, q) - 300) }))
      .filter((x) => x.s >= 0)
      .sort((a, b) => b.s - a.s)
    return {
      movies: all.filter((m) => m.mediaType === 'movie'),
      series: all.filter((m) => m.mediaType === 'series'),
      other: all.filter((m) => m.mediaType !== 'movie' && m.mediaType !== 'series'),
      addons,
      settings,
      failed: remote.q === q ? remote.groups.filter((g) => g.error) : [],
    }
  }, [q, remote, providers.data, filters])

  // Before typing: what you were watching, then the top of each catalog on Home.
  const continuing = library.data?.continueWatching.map((e) => e.summary) ?? []
  const popular = dedupe((home.data?.rows ?? []).flatMap((r) => r.items.slice(0, 4))).slice(0, 18)
  const searching = remote.loading && q.length >= 2
  // Genres to offer: what the results and suggestions carry, so every choice can match something.
  const genreChoices = useMemo(() => {
    const pool = [...(remote.groups.flatMap((g) => g.items)), ...continuing, ...popular]
    return [...new Set(pool.flatMap((m) => m.genres))].sort()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [remote, library.data, home.data])
  // Same layout as Series, Movies and Discover: the editorial bento first, then the card grid. Before anything is
  // typed it shows what you were watching and the top of your catalogs.
  const titles = results ? [...results.movies, ...results.series, ...results.other] : dedupe([...continuing, ...popular])
  const bento = titles.length >= 5 ? titles.slice(0, 4) : []
  const rest = bento.length ? titles.slice(4) : titles
  const saved = useMemo(() => (library.data ? new Set(library.data.favorites.map((m) => m.id)) : undefined), [library.data])
  const grid = (
    <>
      {bento.length > 0 && <Bento items={bento} saved={saved} />}
      {rest.length > 0 && (
        <div className={`tile-grid${isWide(rest) ? ' wide' : ''}`}>
          {rest.map((m) => <PosterTile key={key(m)} item={m} saved={saved?.has(m.id)} />)}
        </div>
      )}
    </>
  )
  const nothing = results && !searching && results.movies.length + results.series.length + results.other.length + results.addons.length + results.settings.length === 0

  return (
    <div className="search-page">
      <h1 className="sr-only">Search</h1>
      <FilterBar
        value={filters}
        onApply={setFilters}
        onSubmit={() => setRefresh((n) => n + 1)}
        genres={genreChoices}
        live
        autoFocus
        inputId="search-input"
        placeholder="Search"
      />
      {searching && <span className="search-hint">Asking your add-ons…</span>}

      {!results && (
        <>
          {home.loading && titles.length === 0 ? <SkeletonGrid count={12} /> : grid}
          {!home.loading && titles.length === 0 && (
            <p className="search-hint">Type a title, an add-on or a setting. Add a catalog add-on to search movies and series.</p>
          )}
        </>
      )}

      {results && (
        <>
          <span className="sr-only" role="status">{searching ? 'Searching your add-ons' : nothing ? 'No matches' : 'Results updated'}</span>
          {titles.length > 0 && <div className="section-title search-titles"><h2>Movies & series</h2><span className="sub">{titles.length} result{titles.length === 1 ? '' : 's'}</span></div>}
          {searching && titles.length === 0 ? <SkeletonGrid count={12} /> : grid}
          {results.addons.length > 0 && (
            <section className="section search-more">
              <div className="section-title"><h2>Add-ons</h2></div>
              <div className="result-list">
                {results.addons.map((p) => (
                  <Link key={p.manifest.id} className="result-row" to="/addons">
                    <span className="ico">{p.manifest.logo ? <img src={artUrl(p.manifest.logo)} alt="" referrerPolicy="no-referrer" /> : <Icon.Puzzle />}</span>
                    <span className="grow">
                      <span className="t" style={{ display: 'block' }}>{p.manifest.name}</span>
                      <span className="s" style={{ display: 'block' }}>{p.enabled ? 'Installed' : 'Installed, turned off'}{p.manifest.description ? ` · ${p.manifest.description}` : ''}</span>
                    </span>
                    <Icon.ChevronRight />
                  </Link>
                ))}
              </div>
            </section>
          )}
          {results.settings.length > 0 && (
            <section className="section">
              <div className="section-title"><h2>Settings</h2></div>
              <div className="result-list">
                {results.settings.map((x) => (
                  <Link key={x.tab} className="result-row" to={x.tab === 'general' ? '/settings' : `/settings?tab=${x.tab}`}>
                    <span className="ico"><Icon.Gear /></span>
                    <span className="grow"><span className="t" style={{ display: 'block' }}>{x.label}</span></span>
                    <Icon.ChevronRight />
                  </Link>
                ))}
              </div>
            </section>
          )}
          {results.failed.length > 0 && (
            <p className="search-hint">Not searched: {results.failed.map((g) => g.providerName).join(', ')} didn't answer.</p>
          )}
          {nothing && <p className="search-hint">Nothing matches “{q}”. Try another title, or add an add-on with a searchable catalog.</p>}
        </>
      )}
    </div>
  )
}
