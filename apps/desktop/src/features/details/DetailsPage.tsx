import { useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import { episodeLabel, fmtDate, fmtTime, pct, typeLabel } from '../../services/format'
import type { MediaType, PlayableRef, Video } from '../../services/types'
import { useAppEvents, useAsync, usePlaybackSession, usePlayerActions, useSettings, useToast } from '../../app/state'
import { Art, DetailsSkeleton, ErrorNotice, MetaLine, Rating, Spinner } from '../../components/ui'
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
  const [favBusy, setFavBusy] = useState(false)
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

  return (
    <div className="details">
      {backdrop && art.ready && <div className="details-backdrop" style={{ backgroundImage: `url("${artUrl(backdrop).replace(/["\\]/g, encodeURIComponent)}")` }} />}
      <div className="details-body">
        <div className={`details-poster ${d.posterShape ?? 'poster'}`}><Art src={d.poster} alt={d.name} /></div>
        <div className="details-info">
          <MetaLine
            items={[
              <span key="t" className="chip">{typeLabel(d.mediaType)}</span>,
              d.releaseInfo,
              d.runtime,
              <Rating key="r" value={d.rating} />,
              view.data!.offline ? <span key="o" className="chip warn"><Icon.Wifi /> Offline</span> : null,
            ]}
          />
          <h1>{d.name}</h1>
          {d.genres.length > 0 && <div className="meta-line">{d.genres.map((g) => <span key={g} className="chip">{g}</span>)}</div>}
          {d.description && <p className="desc">{d.description}</p>}
          <div className="details-actions">
            {main && (
              <button className="btn primary lg" onClick={() => quickPlay(main)} disabled={quickBusy}>
                {quickBusy ? <Spinner small /> : <Icon.Play />} {nowPlayingHere ? 'Playing now' : playLabel}
              </button>
            )}
            {main && (
              <button className="btn lg" onClick={() => setDrawer(main)}>
                <Icon.Layers /> Sources
              </button>
            )}
            <button className={`btn lg fav${view.data!.favorite ? ' on' : ''}`} onClick={toggleFavorite} disabled={favBusy} aria-pressed={view.data!.favorite}>
              <Icon.Heart /> {view.data!.favorite ? 'In library' : 'Add to library'}
            </button>
          </div>
          {quickBusy && <p className="muted" role="status" style={{ margin: '8px 0 0' }}>Finding a working source… slow providers can take up to 40 seconds.</p>}
          {!isSeries && movieProgress && !movieProgress.completed && movieProgress.positionMs > 0 && (
            <div className="resume-meter">
              <div className="bar"><span style={{ width: `${pct(movieProgress.positionMs, movieProgress.durationMs)}%` }} /></div>
              {fmtTime(movieProgress.durationMs - movieProgress.positionMs)} left
            </div>
          )}
          {(d.cast.length > 0 || d.directors.length > 0) && (
            <dl className="credits">
              {d.directors.length > 0 && (<><dt>Director</dt><dd>{d.directors.join(', ')}</dd></>)}
              {d.cast.length > 0 && (<><dt>Cast</dt><dd>{d.cast.slice(0, 8).join(', ')}</dd></>)}
            </dl>
          )}
        </div>
      </div>

      {isSeries && (
        <section className="episodes">
          <div className="section-title"><h2>Episodes</h2><span className="sub">{d.videos.length} total</span></div>
          {seasons.length > 1 && (
            <div className="seg season-tabs" role="tablist" aria-label="Seasons" onKeyDown={onTabKeys}>
              {seasons.map(([n]) => (
                <button key={n} role="tab" tabIndex={season === n ? 0 : -1} aria-selected={season === n} className={season === n ? 'active' : ''} onClick={() => setSeason(n)}>
                  {n === 0 ? 'Specials' : `Season ${n}`}
                </button>
              ))}
            </div>
          )}
          <div className="episode-list">
            {episodes.map((v) => {
              const p = progressByVideo.get(v.id)
              const current = resume?.videoId === v.id
              const label = episodeLabel(v.season, v.episode)
              return (
                <button
                  key={v.id}
                  className={`episode${current ? ' current' : ''}`}
                  onClick={() => setDrawer({ target: { mediaType: 'series', id: d.id, videoId: v.id }, title: d.name, subtitle: `${label ?? ''} · ${v.title}` })}
                >
                  <div className={`ep-num${p?.completed ? ' watched' : ''}`}>{p?.completed ? <Icon.Check /> : v.episode ?? '•'}</div>
                  <div style={{ minWidth: 0 }}>
                    <div className="ep-title">{v.title}</div>
                    {v.overview && <div className="ep-overview">{v.overview}</div>}
                    {p && !p.completed && p.positionMs > 0 && <div className="ep-progress"><span style={{ width: `${pct(p.positionMs, p.durationMs)}%` }} /></div>}
                  </div>
                  <div className="ep-side">
                    {current && <span className="chip accent">Up next</span>}
                    {v.released && <span>{fmtDate(v.released)}</span>}
                    <Icon.ChevronRight width={18} />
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
