import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import { episodeLabel, fmtDate, fmtTime, pct } from '../../services/format'
import type { MediaType, PlayableRef, Video } from '../../services/types'
import { useAppEvents, useAsync, usePlaybackSession, usePlayerActions, useSettings, useBusyToast, useToast } from '../../app/state'
import { Art, DetailsSkeleton, ErrorNotice, Spinner } from '../../components/ui'
import { CollectionButton, RateButton } from '../../components/TitleActions'
import { ClearLogo, HeroKicker, HeroMeta } from '../home/heroParts'
import { Popover } from '../../components/Popover'
import { WideCard } from '../../components/Cards'
import * as Icon from '../../components/Icons'
import { SourcesDrawer } from './SourcesDrawer'
import { artUrl, useArtwork } from '../../services/artwork'
import { useAmbient } from '../../services/ambient'
import { addTitles } from '../../services/titleIndex'
import { Select } from '../../components/Select'

interface DrawerState { target: PlayableRef; title: string; subtitle?: string | null }

export function DetailsPage() {
  const { type, id } = useParams()
  const [params, setParams] = useSearchParams()
  const provider = params.get('provider')
  const mediaType = (type ?? 'movie') as MediaType
  const view = useAsync(() => api.details(mediaType, id!, provider), [mediaType, id, provider])
  const { settings } = useSettings()
  const { play } = usePlayerActions()
  const { nowPlaying } = usePlaybackSession()
  const toast = useToast()
  const nav = useNavigate()
  const [drawer, setDrawer] = useState<DrawerState | null>(null)
  const [quickBusy, setQuickBusy] = useState(false)
  useBusyToast(quickBusy, 'Finding a working source… slow providers can take up to 40 seconds.')
  const [favBusy, setFavBusy] = useState(false)
  const autoPlayed = useRef(false)

  useAppEvents((e) => {
    if (e.kind === 'libraryChanged') view.reload()
  })
  // "More like this" for movies: titles from your Home catalogs that share a genre (the core caches these rows).
  const relatedRows = useAsync(() => (mediaType === 'movie' ? api.home().then((h) => h.rows) : Promise.resolve([])), [mediaType])

  const d = view.data?.details
  // Tint the page with the backdrop's color, and show the backdrop once it has loaded (it fades in whole).
  const backdrop = d?.background ?? d?.poster ?? null
  const art = useArtwork(backdrop, true)
  useAmbient(art.ready ? art.tint : null)
  useEffect(() => {
    if (d) addTitles([d])
  }, [d])
  const progressByVideo = useMemo(() => new Map((view.data?.progress ?? []).map((p) => [p.key.videoId, p])), [view.data])
  const seasons = useMemo(() => {
    const s = new Map<number, Video[]>()
    for (const v of d?.videos ?? []) {
      const n = v.season ?? 0
      if (!s.has(n)) s.set(n, [])
      s.get(n)!.push(v)
    }
    return [...s.entries()].sort(([a], [b]) => (a === 0 ? 1 : b === 0 ? -1 : a - b))
  }, [d])
  const [season, setSeason] = useState<number | null>(null)
  useEffect(() => {
    if (!d) return
    const resumeVid = view.data?.resume?.videoId
    const fromResume = d.videos.find((v) => v.id === resumeVid)?.season
    setSeason(fromResume ?? seasons[0]?.[0] ?? null)
  }, [d?.id, seasons.length]) // eslint-disable-line react-hooks/exhaustive-deps

  const isSeries = (d?.videos.length ?? 0) > 0

  /** What the main Play button plays. */
  const mainTarget = (): DrawerState | null => {
    if (!d) return null
    if (!isSeries) return { target: { mediaType: d.mediaType, id: d.id }, title: d.name }
    const vid = view.data?.resume?.videoId ?? seasons[0]?.[1][0]?.id
    const v = d.videos.find((x) => x.id === vid)
    if (!v) return null
    return { target: { mediaType: 'series', id: d.id, videoId: v.id }, title: d.name, subtitle: `${episodeLabel(v.season, v.episode) ?? ''} · ${v.title}` }
  }

  const quickRunning = useRef(false)
  const quickPlay = async (s: DrawerState) => {
    if (!settings?.quickPlay) return setDrawer(s)
    if (quickRunning.current) return // already looking for a source; more clicks would only ask the add-ons again
    quickRunning.current = true
    setQuickBusy(true)
    try {
      const res = await api.streams(s.target)
      const best = res.streams.find((x) => x.playable)
      if (!best) return setDrawer(s)
      if (await play(best.id, false)) nav('/player')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not load sources')
      setDrawer(s)
    } finally {
      quickRunning.current = false
      setQuickBusy(false)
    }
  }

  // A different title is a new page: the play-on-open request starts over.
  useEffect(() => {
    autoPlayed.current = false
  }, [mediaType, id, provider])

  // ?play=1 (from the home hero) starts playback once *this* title's details are loaded (the previous title's stay on
  // screen until they arrive).
  useEffect(() => {
    if (!d || d.id !== id || autoPlayed.current || params.get('play') !== '1') return
    autoPlayed.current = true
    const next = new URLSearchParams(params)
    next.delete('play')
    next.delete('v')
    setParams(next, { replace: true })
    // ?v=<videoId> (a Continue Watching card's "Next episode") plays that episode instead of the resume point.
    const want = d.videos.find((x) => x.id === params.get('v'))
    const t: DrawerState | null = want
      ? { target: { mediaType: 'series', id: d.id, videoId: want.id }, title: d.name, subtitle: `${episodeLabel(want.season, want.episode) ?? ''} · ${want.title}` }
      : mainTarget()
    if (t) quickPlay(t)
  }, [d, id]) // eslint-disable-line react-hooks/exhaustive-deps

  // ?sources=1 (the hero's Sources button) opens the Sources window for what Watch now would play.
  useEffect(() => {
    if (!d || d.id !== id || params.get('sources') !== '1') return
    const next = new URLSearchParams(params)
    next.delete('sources')
    setParams(next, { replace: true })
    const t = mainTarget()
    if (t) setDrawer(t)
  }, [d, id]) // eslint-disable-line react-hooks/exhaustive-deps

  if (view.loading && !view.data) return <DetailsSkeleton />
  if (view.error) return <div style={{ padding: '20px 32px' }}><ErrorNotice error={view.error} onRetry={view.reload} /></div>
  if (!d) return null

  const toggleFavorite = async () => {
    setFavBusy(true)
    try {
      const fav = await api.setFavorite(d.mediaType, d.id, !view.data!.favorite)
      view.setData({ ...view.data!, favorite: fav })
      toast('ok', fav ? 'Added to your library' : 'Removed from your library')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not update')
    } finally {
      setFavBusy(false)
    }
  }

  const resume = view.data!.resume
  const main = mainTarget()
  const nowPlayingHere = nowPlaying?.summary.id === d.id
  const movieProgress = progressByVideo.get('')
  const playLabel = resume?.label ?? (isSeries ? `Play ${episodeLabel(seasons[0]?.[1][0]?.season, seasons[0]?.[1][0]?.episode) ?? ''}`.trim() : 'Play')
  const episodes = seasons.find(([n]) => n === season)?.[1] ?? []

  // The bar above the actions: how far into the title (or the episode to resume) you are.
  const meter = !isSeries
    ? movieProgress && !movieProgress.completed && movieProgress.positionMs > 0
      ? { pos: movieProgress.positionMs, dur: movieProgress.durationMs, what: null as string | null }
      : null
    : resume && resume.positionMs > 0 && resume.durationMs > 0
      ? { pos: resume.positionMs, dur: resume.durationMs, what: resume.label }
      : null
  const credits = [...d.directors.map((n) => ({ name: n, role: 'Director' })), ...d.cast.slice(0, 12).map((n) => ({ name: n, role: 'Cast' }))]
  const watchedAll = isSeries && d.videos.length > 0 && d.videos.every((v) => progressByVideo.get(v.id)?.completed)
  const status = watchedAll || movieProgress?.completed ? 'Watched' : meter ? 'In progress' : view.data!.favorite ? 'In your library' : null
  const length = isSeries ? `${d.videos.length} episode${d.videos.length > 1 ? 's' : ''}` : d.runtime
  const similar = (relatedRows.data ?? [])
    .flatMap((r) => r.items)
    .filter((m, i, all) => m.id !== d.id && m.mediaType === d.mediaType && m.genres.some((g) => d.genres.includes(g)) && all.findIndex((x) => x.id === m.id) === i)
    .slice(0, 9)

  const castShort = d.cast.slice(0, 3)
  const jumpTo = (id: string) => () => document.getElementById(id)?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  const bgStyle = backdrop ? { backgroundImage: `url("${artUrl(backdrop).replace(/["\\]/g, encodeURIComponent)}")` } : undefined

  return (
    <div className="details">
      {/* The title's own backdrop, dimmed, behind the centred panel */}
      {backdrop && art.ready && <div className="details-scene" aria-hidden="true" style={bgStyle} />}
      <article className="details-panel" aria-labelledby="details-title">
        <section className="dp-hero">
          {backdrop && art.ready && <div className="dp-art" style={bgStyle} />}
          <button className="dp-close" onClick={() => nav(-1)} aria-label="Back" title="Back"><Icon.X /></button>
          <div className="dp-title" id="details-title">
            <HeroKicker type={d.mediaType} genre={d.genres[0]} />
            <ClearLogo name={d.name} logo={d.logo} />
          </div>
          {meter && (
            <div className="resume-meter dp-meter">
              <div className="bar" role="progressbar" aria-label="Watched" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct(meter.pos, meter.dur))}>
                <span style={{ width: `${pct(meter.pos, meter.dur)}%` }} />
              </div>
              <span>
                {meter.what && <span className="what">{meter.what}, </span>}
                {fmtTime(Math.max(0, meter.dur - meter.pos))} left
              </span>
            </div>
          )}
          <div className="dp-bar">
            <div className="hero-actions details-actions">
              {main && (
                <button className="btn cta" onClick={() => quickPlay(main)} disabled={quickBusy}>
                  {quickBusy ? <Spinner small /> : <Icon.Play className="play-glyph" />} {nowPlayingHere ? 'Playing now' : resume ? playLabel : 'Play'}
                </button>
              )}
              {main && (
                <button className="icon-btn round glass" onClick={() => setDrawer(main)} aria-label="Sources" title="Sources">
                  <Icon.Download />
                </button>
              )}
              <button
                className={`icon-btn round glass${view.data!.favorite ? ' on' : ''}`}
                onClick={toggleFavorite}
                disabled={favBusy}
                aria-pressed={view.data!.favorite}
                aria-label={view.data!.favorite ? 'Remove from your library' : 'Add to your library'}
                title={view.data!.favorite ? 'In your library' : 'Add to library'}
              >
                {view.data!.favorite ? <Icon.Check /> : <Icon.Plus />}
              </button>
              <RateButton item={d} />
              <CollectionButton item={d} />
            </div>
          </div>
        </section>

        <div className="dp-body">
          <div className="dp-info">
            <div className="dp-main">
              <HeroMeta rating={d.rating} items={[d.releaseInfo, length]} status={view.data!.offline ? <><Icon.Wifi /> Offline copy</> : status} />
              {d.description && <p className="dp-synopsis">{d.description}</p>}
            </div>
            <dl className="dp-facts">
              {castShort.length > 0 && (
                <div>
                  <dt>Cast:</dt>
                  <dd>
                    {castShort.join(', ')}
                    {d.cast.length > castShort.length && <>, <button className="dp-more" onClick={jumpTo('about-h')}>more</button></>}
                  </dd>
                </div>
              )}
              {d.genres.length > 0 && <div><dt>Genres:</dt><dd>{d.genres.join(', ')}</dd></div>}
              {d.directors.length > 0 && <div><dt>Director:</dt><dd>{d.directors.join(', ')}</dd></div>}
            </dl>
          </div>

          {isSeries && (
            <section className="dp-section" aria-labelledby="episodes-h">
              <div className="dp-head">
                <h2 id="episodes-h">Episodes</h2>
                {seasons.length > 1 ? (
                  <Select
                    className="season-select"
                    ariaLabel="Season"
                    value={String(season ?? '')}
                    onChange={(v) => setSeason(Number(v))}
                    options={seasons.map(([n]) => ({ value: String(n), label: n === 0 ? 'Specials' : `Season ${n}` }))}
                  />
                ) : null}
              </div>
              <div className="episode-grid">
                {episodes.map((v) => {
                  const p = progressByVideo.get(v.id)
                  const current = resume?.videoId === v.id
                  const label = episodeLabel(v.season, v.episode)
                  const upcoming = !!v.released && Date.parse(v.released) > Date.now()
                  const started = !!p && !p.completed && p.positionMs > 0
                  const open = () => setDrawer({ target: { mediaType: 'series', id: d.id, videoId: v.id }, title: d.name, subtitle: `${label ?? ''} · ${v.title}` })
                  return (
                    <article key={v.id} className={`episode${current ? ' current' : ''}`}>
                      <button className="ep-thumb" onClick={open} aria-label={`${label ?? 'Episode'}: ${v.title}. Choose a source`}>
                        <Art src={v.thumbnail ?? d.background} alt="" fallback={label ?? ''} />
                        {p?.completed ? (
                          <span className="ep-badge done"><Icon.Check /> Watched</span>
                        ) : started || current ? (
                          <span className="ep-badge cont"><Icon.Play /> Continue watching</span>
                        ) : upcoming ? (
                          <span className="ep-badge"><Icon.Clock /> {`Airs ${fmtDate(v.released!)}`}</span>
                        ) : null}
                        {started && <div className="progress-track"><div className="progress-fill" style={{ width: `${pct(p.positionMs, p.durationMs)}%` }} /></div>}
                        <span className="ep-play" aria-hidden="true"><span><Icon.Play /></span></span>
                      </button>
                      <div className="ep-num">{v.episode != null ? `Episode ${v.episode}` : 'Special'}</div>
                      <div className="ep-head">
                        <h3 className="ep-title">{v.title}</h3>
                        <Popover label={`More for ${v.title}`} triggerClass="icon-btn round ep-more" className="ep-menu" trigger={<Icon.More />}>
                          {(close) => (
                            <div className="pop-menu">
                              <button className="pop-row" onClick={() => (close(), open())}><Icon.Layers /><span className="grow">Choose a source</span></button>
                              <button
                                className="pop-row"
                                onClick={() => {
                                  close()
                                  api.setWatched('series', d.id, v.id, !p?.completed).then(
                                    () => (toast('ok', p?.completed ? 'Marked as not watched' : 'Marked as watched'), view.reload()),
                                    (e) => toast('error', isAppError(e) ? e.message : 'Could not update'),
                                  )
                                }}
                              >
                                <Icon.Check /><span className="grow">{p?.completed ? 'Mark as not watched' : 'Mark as watched'}</span>
                              </button>
                            </div>
                          )}
                        </Popover>
                      </div>
                      <p className="ep-overview">{v.overview || 'No synopsis from your add-ons yet.'}</p>
                    </article>
                  )
                })}
              </div>
            </section>
          )}

          {similar.length > 0 && (
            <section className="dp-section" aria-labelledby="more-h">
              <div className="dp-head">
                <h2 id="more-h">More like this</h2>
                <Link className="see-all" to={`/discover?type=${d.mediaType}${d.genres[0] ? `&genre=${encodeURIComponent(d.genres[0])}` : ''}`}>Explore all <Icon.ChevronRight /></Link>
              </div>
              <div className="dp-more-grid">{similar.slice(0, similar.length >= 3 ? similar.length - (similar.length % 3) : similar.length).map((m) => <WideCard key={m.id} item={m} />)}</div>
            </section>
          )}

          <section className="dp-section dp-about" aria-labelledby="about-h">
            <h2 id="about-h">About <strong>{d.name}</strong></h2>
            {credits.length > 0 && (
              <ul className="credits-row" role="list" aria-label="Cast and crew">
                {credits.map((c) => (
                  <li key={`${c.role}:${c.name}`} className="credit">
                    <span className="portrait" aria-hidden="true">{initials(c.name)}</span>
                    <span className="credit-name">{c.name}</span>
                    <span className="credit-role">{c.role}</span>
                  </li>
                ))}
              </ul>
            )}
            <dl className="dp-lines">
              {credits.length === 0 && d.cast.length > 0 && <div><dt>Cast:</dt><dd>{d.cast.join(', ')}</dd></div>}
              {d.genres.length > 0 && <div><dt>Genres:</dt><dd>{d.genres.join(', ')}</dd></div>}
              {d.releaseInfo && <div><dt>Released:</dt><dd>{d.releaseInfo}</dd></div>}
              {length && <div><dt>{isSeries ? 'Episodes:' : 'Runtime:'}</dt><dd>{isSeries ? d.videos.length : length}</dd></div>}
              {d.rating ? <div><dt>IMDb rating:</dt><dd>{d.rating.toFixed(1)}</dd></div> : null}
            </dl>
          </section>
        </div>
      </article>

      {drawer && (
        <SourcesDrawer
          target={drawer.target}
          title={drawer.title}
          subtitle={drawer.subtitle}
          progress={progressByVideo.get(drawer.target.videoId ?? '')}
          onClose={() => setDrawer(null)}
        />
      )}
    </div>
  )
}

/** Up to two initials for a portrait placeholder (add-ons send names, not photos). */
function initials(name: string) {
  const parts = name.trim().split(/\s+/).filter(Boolean)
  return ((parts[0]?.[0] ?? '') + (parts.length > 1 ? parts[parts.length - 1]![0] : '')).toUpperCase()
}

