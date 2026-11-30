import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { api } from '../../services/api'
import { useAsync } from '../../app/state'
import { artUrl } from '../../services/artwork'
import { addTitles, findTitles, matchScore } from '../../services/titleIndex'
import type { MediaSummary, SearchGroup } from '../../services/types'
import { isWide, PosterCard, Row, SkeletonRow, Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'

/** Settings sections the search can jump to, with the words each answers to. */
const SETTINGS: [tab: string, label: string, keywords: string][] = [
  ['general', 'General', 'theme appearance dark light profiles interface size'],
  ['previews', 'Previews', 'trailer autoplay muted sound preview'],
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
function useLiveSearch(q: string) {
  const [remote, setRemote] = useState<{ q: string; groups: SearchGroup[]; loading: boolean }>({ q: '', groups: [], loading: false })
  useEffect(() => {
    if (q.length < 2) return setRemote({ q, groups: [], loading: false })
    setRemote((r) => ({ ...r, loading: true }))
    let live = true
    // Asking the add-ons is slow and costs requests: wait until typing pauses.
    const t = window.setTimeout(() => {
      api.search(q).then(
        (groups) => live && setRemote({ q, groups, loading: false }),
        () => live && setRemote({ q, groups: [], loading: false }),
      )
    }, 350)
    return () => {
      live = false
      window.clearTimeout(t)
    }
  }, [q])
  return remote
}

export function SearchPage() {
  const [params, setParams] = useSearchParams()
  const [text, setText] = useState(params.get('q') ?? '')
  const q = text.trim()
  const input = useRef<HTMLInputElement>(null)
  useEffect(() => input.current?.focus(), [])
  // The query lives in the address too, so Back from a title returns to these results.
  useEffect(() => {
    const t = window.setTimeout(() => setParams(q ? { q } : {}, { replace: true }), 300)
    return () => window.clearTimeout(t)
  }, [q, setParams])

  const remote = useLiveSearch(q)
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
    const all = dedupe([...local, ...fromAddons])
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
  }, [q, remote, providers.data])

  // Before typing: what you were watching, then the top of each catalog on Home.
  const continuing = library.data?.continueWatching.map((e) => e.summary) ?? []
  const popular = dedupe((home.data?.rows ?? []).flatMap((r) => r.items.slice(0, 4))).slice(0, 18)
  const searching = remote.loading && q.length >= 2
  const nothing = results && !searching && results.movies.length + results.series.length + results.other.length + results.addons.length + results.settings.length === 0

  return (
    <div className="search-page">
      <h1 className="sr-only">Search</h1>
      <form className="search-field" role="search" onSubmit={(e) => e.preventDefault()}>
        <Icon.Search />
        <input
          id="search-input"
          ref={input}
          type="search"
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Search movies, series, add-ons and settings"
          aria-label="Search"
          maxLength={200}
          spellCheck={false}
          autoComplete="off"
        />
        {searching && <Spinner small />}
        {text && (
          <button type="button" className="icon-btn round" aria-label="Clear search" onClick={() => (setText(''), input.current?.focus())}><Icon.X /></button>
        )}
      </form>

      {!results && (
        <>
          {continuing.length > 0 && (
            <section className="section">
              <div className="section-title"><h2>Pick up where you left off</h2></div>
              <Row>{continuing.map((m) => <PosterCard key={key(m)} item={m} />)}</Row>
            </section>
          )}
          {home.loading && <SkeletonRow />}
          {popular.length > 0 && (
            <section className="section">
              <div className="section-title"><h2>Top of your catalogs</h2><span className="sub">From the add-ons on Home</span></div>
              <Row className={isWide(popular) ? 'wide' : ''}>{popular.map((m) => <PosterCard key={key(m)} item={m} />)}</Row>
            </section>
          )}
          {!home.loading && continuing.length === 0 && popular.length === 0 && (
            <p className="search-hint">Type a title, an add-on or a setting. Add a catalog add-on to search movies and series.</p>
          )}
        </>
      )}

      {results && (
        <>
          <span className="sr-only" role="status">{searching ? 'Searching your add-ons' : nothing ? 'No matches' : 'Results updated'}</span>
          {([['Movies', results.movies], ['Series', results.series], ['Other', results.other]] as const).map(([label, items]) =>
            items.length > 0 ? (
              <section className="section" key={label}>
                <div className="section-title"><h2>{label}</h2><span className="sub">{items.length}</span></div>
                <Row className={isWide(items) ? 'wide' : ''}>{items.map((m) => <PosterCard key={key(m)} item={m} />)}</Row>
              </section>
            ) : null,
          )}
          {searching && results.movies.length + results.series.length === 0 && <SkeletonRow />}
          {results.addons.length > 0 && (
            <section className="section">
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
