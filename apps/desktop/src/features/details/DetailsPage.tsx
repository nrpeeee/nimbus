import { useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import { episodeLabel, fmtDate, fmtTime, pct } from '../../services/format'
import type { MediaType, PlayableRef, Video } from '../../services/types'
import { useAppEvents, useAsync, usePlaybackSession, usePlayerActions, useSettings, useBusyToast, useToast } from '../../app/state'
import { Art, DetailsSkeleton, ErrorNotice, Spinner } from '../../components/ui'
import { CollectionButton, RateButton } from '../../components/TitleActions'
import { TitleMeta } from '../home/Hero'
import { onTabKeys } from '../../components/a11y'
import * as Icon from '../../components/Icons'
import { SourcesDrawer } from './SourcesDrawer'
import { artUrl, useArtwork } from '../../services/artwork'
import { useAmbient } from '../../services/ambient'
import { addTitles } from '../../services/titleIndex'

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
  const [moreText, setMoreText] = useState(false)
  const autoPlayed = useRef(false)

  useAppEvents((e) => {
    if (e.kind === 'libraryChanged') view.reload()
  })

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
    setParams(next, { replace: true })
    const t = mainTarget()
    if (t) quickPlay(t)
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
  const longText = (d.description?.length ?? 0) > 140

  return (
    <div className="details">
      <section className="details-hero">
        {backdrop && art.ready && <div className="details-backdrop" style={{ backgroundImage: `url("${artUrl(backdrop).replace(/["\\]/g, encodeURIComponent)}")` }} />}
        <div className="details-info">
          <TitleMeta
            type={d.mediaType}
            year={d.releaseInfo}
            runtime={d.runtime}
            rating={d.rating}
            extra={view.data!.offline ? <span className="chip warn"><Icon.Wifi /> Offline</span> : undefined}
          />
          <h1>{d.name}</h1>
          {d.genres.length > 0 && (
            <div className="genre-pills">{d.genres.slice(0, 5).map((g) => <span key={g} className="genre-pill">{g}</span>)}</div>
          )}
          {d.description && <p className={`synopsis${moreText ? ' open' : ''}`}>{d.description}</p>}
          {longText && (
            <button className="more-link" onClick={() => setMoreText((v) => !v)} aria-expanded={moreText}>{moreText ? 'Less' : 'More'}</button>
          )}
          {meter && (
            <div className="resume-meter">
              <div className="bar" role="progressbar" aria-label="Watched" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct(meter.pos, meter.dur))}>
                <span style={{ width: `${pct(meter.pos, meter.dur)}%` }} />
              </div>
              <span>
                {meter.what && <span className="what">{meter.what} · </span>}
                {fmtTime(Math.max(0, meter.dur - meter.pos))} left
              </span>
            </div>
          )}
          <div className="details-actions">
            {main && (
              <button className="btn cta" onClick={() => quickPlay(main)} disabled={quickBusy}>
                {quickBusy ? <Spinner small /> : <Icon.Play className="play-glyph" />} {nowPlayingHere ? 'Playing now' : playLabel}
              </button>
            )}
            {main && (
              <button className="btn glass" onClick={() => setDrawer(main)}>
                <Icon.Layers /> Sources
              </button>
            )}
            <button className={`btn glass${view.data!.favorite ? ' on' : ''}`} onClick={toggleFavorite} disabled={favBusy} aria-pressed={view.data!.favorite}>
              {view.data!.favorite ? <Icon.Check /> : <Icon.Plus />} {view.data!.favorite ? 'In library' : 'Add to library'}
            </button>
            <RateButton item={d} pill />
            <CollectionButton item={d} pill />
          </div>
        </div>
      </section>

      {credits.length > 0 && (
        <section className="details-section" aria-labelledby="credits-h">
          <div className="section-title"><h2 id="credits-h">Cast & crew</h2></div>
          <ul className="credits-row" role="list">
            {credits.map((c) => (
              <li key={`${c.role}:${c.name}`} className="credit">
                <span className="portrait" style={{ background: portraitColor(c.name) }} aria-hidden="true">{initials(c.name)}</span>
                <span className="credit-name">{c.name}</span>
                <span className="credit-role">{c.role}</span>
              </li>
            ))}
          </ul>
        </section>
      )}

      {isSeries && (
        <section className="details-section" aria-labelledby="episodes-h">
          <div className="section-title"><h2 id="episodes-h">Episodes</h2><span className="sub">{d.videos.length} total</span></div>
          {seasons.length > 1 && (
            <div className="seg season-tabs" role="tablist" aria-label="Seasons" onKeyDown={onTabKeys}>
              {seasons.map(([n]) => (
                <button key={n} role="tab" tabIndex={season === n ? 0 : -1} aria-selected={season === n} className={season === n ? 'active' : ''} onClick={() => setSeason(n)}>
                  {n === 0 ? 'Specials' : `Season ${n}`}
                </button>
              ))}
            </div>
          )}
          <div className="episode-grid">
            {episodes.map((v) => {
              const p = progressByVideo.get(v.id)
              const current = resume?.videoId === v.id
              const label = episodeLabel(v.season, v.episode)
              const upcoming = !!v.released && Date.parse(v.released) > Date.now()
              const started = !!p && !p.completed && p.positionMs > 0
              return (
                <button
                  key={v.id}
                  className={`episode${current ? ' current' : ''}`}
                  onClick={() => setDrawer({ target: { mediaType: 'series', id: d.id, videoId: v.id }, title: d.name, subtitle: `${label ?? ''} · ${v.title}` })}
                  aria-label={`${label ?? 'Episode'}: ${v.title}. Choose a source`}
                >
                  <div className="ep-head">
                    <span className="ep-num">{v.episode != null ? `E${v.episode}` : '•'}</span>
                    <span className="ep-title">{v.title}</span>
                  </div>
                  <div className="ep-thumb">
                    <Art src={v.thumbnail ?? d.background} alt="" fallback={label ?? ''} />
                    {started && <div className="progress-track"><div className="progress-fill" style={{ width: `${pct(p.positionMs, p.durationMs)}%` }} /></div>}
                    <span className="ep-play" aria-hidden="true"><span><Icon.Play /></span></span>
                  </div>
                  <p className="ep-overview">{v.overview || 'No synopsis from your add-ons yet.'}</p>
                  <div className="ep-foot">
                    <span>
                      {p && p.durationMs > 0 ? `${Math.round(p.durationMs / 60000)} min` : null}
                      {p && p.durationMs > 0 && v.released ? ' · ' : null}
                      {v.released ? (upcoming ? `Airs ${fmtDate(v.released)}` : fmtDate(v.released)) : null}
                    </span>
                    {p?.completed ? (
                      <span className="ep-status done"><Icon.Check /> Watched</span>
                    ) : current ? (
                      <span className="ep-status next"><Icon.Play /> Up next</span>
                    ) : started ? (
                      <span className="ep-status part">{fmtTime(Math.max(0, p.durationMs - p.positionMs))} left</span>
                    ) : upcoming ? (
                      <span className="ep-status"><Icon.Clock /> Not out yet</span>
                    ) : (
                      <span className="ep-status"><Icon.Layers /> Sources</span>
                    )}
                  </div>
                </button>
              )
            })}
          </div>
        </section>
      )}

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

/** A muted, stable color per person, so the same name always gets the same portrait. */
function portraitColor(name: string) {
  let h = 0
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) % 360
  return `linear-gradient(145deg, hsl(${h} 28% 26%), hsl(${(h + 40) % 360} 24% 16%))`
}
