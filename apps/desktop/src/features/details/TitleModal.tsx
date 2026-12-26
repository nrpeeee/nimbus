import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { Bookmark, Check, Play, Radio, WifiOff, X } from 'lucide-react'
import { api, isAppError } from '../../services/api'
import { episodeLabel, fmtDate, fmtRemaining, isLiveType, pct, typeLabel } from '../../services/format'
import type { MediaType, PlayableRef, StreamsView, Video } from '../../services/types'
import { useAppEvents, useAsync, useBusyToast, usePlaybackSession, usePlayerActions, useSettings, useToast } from '../../app/state'
import { Art, ErrorNotice, Spinner, hasRating } from '../../components/ui'
import { BTN_GLASS, BTN_PRIMARY, SEGMENT, SEGMENTS, SEGMENT_IDLE, SEGMENT_ON, TAG_ACCENT, TAG_WARN } from '../../components/glass'
import { onTabKeys, useFocusTrap } from '../../components/a11y'
import { addTitles } from '../../services/titleIndex'
import { invalidateDetails } from '../../services/detailsCache'
import { StreamList, streamQuality } from './Streams'

/**
 * The title dialog, opened by any `/title/:type/:id` address over the page it was opened from (the shell keeps that
 * page underneath). Closing goes back, or to Home when the title was opened directly (a deep link).
 */
export function TitleModal() {
  const nav = useNavigate()
  const close = useCallback(() => {
    const idx = (window.history.state as { idx?: number } | null)?.idx ?? 0
    if (idx > 0) nav(-1)
    else nav('/', { replace: true })
  }, [nav])

  const panel = useRef<HTMLDivElement>(null)
  useFocusTrap(panel)
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return
      e.preventDefault()
      close()
    }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [close])

  return (
    <div
      data-overlay
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-[2px] animate-fade sm:p-6"
      onMouseDown={(e) => e.target === e.currentTarget && close()}
    >
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby="title-dialog-name"
        data-nav-scope
        className="relative max-h-[calc(100vh-6rem)] w-full max-w-4xl overflow-y-auto overscroll-contain rounded-[14px] shadow-float nimbus-glass-elevated animate-pop"
      >
        <button
          type="button"
          data-nav
          onClick={close}
          aria-label="Close details"
          className="absolute right-3 top-3 z-20 flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-pearl transition-colors nimbus-glass-art hover:border-white/20 nimbus-focus"
        >
          <X className="h-4 w-4" aria-hidden="true" />
        </button>
        <TitleBody />
      </div>
    </div>
  )
}

interface Target {
  ref: PlayableRef
  /** "S1:E2 · Pilot" for an episode. */
  label?: string
}

function TitleBody() {
  const { type, id } = useParams()
  const [params, setParams] = useSearchParams()
  const provider = params.get('provider')
  const mediaType = (type ?? 'movie') as MediaType
  const view = useAsync(() => api.details(mediaType, id!, provider), [mediaType, id, provider])
  const { settings } = useSettings()
  const player = usePlayerActions()
  const { nowPlaying } = usePlaybackSession()
  const toast = useToast()
  const nav = useNavigate()
  const [favBusy, setFavBusy] = useState(false)

  useAppEvents((e) => {
    if (e.kind === 'libraryChanged') view.reload()
  })

  const d = view.data?.details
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
  const isSeries = (d?.videos.length ?? 0) > 0

  // The chosen episode (series): the one to resume, else the first. Its season's tab is shown.
  const [videoId, setVideoId] = useState<string | null>(null)
  const [season, setSeason] = useState<number | null>(null)
  useEffect(() => {
    if (!d) return
    const first = seasons[0]?.[1][0]
    const start = d.videos.find((v) => v.id === view.data?.resume?.videoId) ?? first
    setVideoId(start?.id ?? null)
    setSeason(start?.season ?? seasons[0]?.[0] ?? null)
  }, [d?.id, seasons.length]) // eslint-disable-line react-hooks/exhaustive-deps

  const video = isSeries ? d?.videos.find((v) => v.id === videoId) : undefined
  const target: Target | null = !d
    ? null
    : !isSeries
      ? { ref: { mediaType: d.mediaType, id: d.id } }
      : video
        ? { ref: { mediaType: 'series', id: d.id, videoId: video.id }, label: `${episodeLabel(video.season, video.episode) ?? ''} · ${video.title}` }
        : null
  const targetKey = target ? `${target.ref.mediaType}/${target.ref.id}/${target.ref.videoId ?? ''}` : ''

  // ── streams for the movie or the chosen episode, shown inline (the design has no separate sources panel)
  // The list and Quick play share one request per title or episode, and every answer is tagged with what it is for:
  // `useAsync` keeps the previous data while the next loads, which must never be shown or played as this episode's.
  const inflight = useRef<{ key: string; promise: Promise<StreamsView> } | null>(null)
  const loadStreams = (ref: PlayableRef, key: string) => {
    if (inflight.current?.key === key) return inflight.current.promise
    const promise = api.streams(ref)
    const entry = { key, promise }
    inflight.current = entry
    const clear = () => {
      if (inflight.current === entry) inflight.current = null
    }
    promise.then(clear, clear)
    return promise
  }
  const streams = useAsync(() => (target ? loadStreams(target.ref, targetKey).then((view) => ({ key: targetKey, view })) : Promise.resolve(null)), [targetKey])
  const streamsView = streams.data?.key === targetKey ? streams.data.view : null
  const [fromStart, setFromStart] = useState(false)
  useEffect(() => setFromStart(false), [targetKey])
  const [busy, setBusy] = useState<string | null>(null)
  const playStream = async (streamId: string) => {
    // One at a time: a second click while a source is still starting would only queue behind it.
    if (busy !== null) return
    setBusy(streamId)
    const ok = await player.play(streamId, fromStart)
    setBusy(null)
    if (ok) nav('/player')
  }

  const showStreams = () => {
    const el = document.getElementById('title-streams')
    el?.scrollIntoView({ behavior: 'smooth', block: 'start' })
    el?.querySelector<HTMLElement>('button')?.focus({ preventScroll: true })
  }

  // ── Play: with Quick play on, start the best source at once; otherwise show the list to choose from.
  const [quickBusy, setQuickBusy] = useState(false)
  useBusyToast(quickBusy, 'Finding a working source… slow providers can take up to 40 seconds.')
  const quickRunning = useRef(false)
  const playMain = async () => {
    if (!target) return
    if (!settings?.quickPlay) return showStreams()
    if (quickRunning.current) return // already looking for a source; more clicks would only ask the add-ons again
    quickRunning.current = true
    setQuickBusy(true)
    try {
      const res = streamsView ?? (await loadStreams(target.ref, targetKey))
      const best = res.streams.find((x) => x.playable)
      if (!best) return showStreams()
      if (await player.play(best.id, false)) nav('/player')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not load sources')
      showStreams()
    } finally {
      quickRunning.current = false
      setQuickBusy(false)
    }
  }

  // ?play=1 (the home hero, Continue Watching, Tune in) plays once *this* title's details are loaded.
  const autoPlayed = useRef(false)
  useEffect(() => {
    autoPlayed.current = false
  }, [mediaType, id, provider])
  useEffect(() => {
    if (!d || d.id !== id || !target || autoPlayed.current || params.get('play') !== '1') return
    autoPlayed.current = true
    const next = new URLSearchParams(params)
    next.delete('play')
    setParams(next, { replace: true })
    playMain()
  }, [d, id, targetKey]) // eslint-disable-line react-hooks/exhaustive-deps

  if (view.loading && !view.data) return <TitleSkeleton />
  if (view.error)
    return (
      <div className="p-6 pt-14">
        <h2 id="title-dialog-name" className="sr-only">Title details</h2>
        <ErrorNotice error={view.error} onRetry={view.reload} />
      </div>
    )
  if (!d) return null
  const data = view.data!

  const toggleFavorite = async () => {
    setFavBusy(true)
    try {
      const fav = await api.setFavorite(d.mediaType, d.id, !data.favorite)
      view.setData({ ...data, favorite: fav })
      invalidateDetails(d)
      toast('ok', fav ? 'Added to your Library' : 'Removed from your Library')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not update')
    } finally {
      setFavBusy(false)
    }
  }

  const live = isLiveType(d.mediaType)
  const resume = data.resume
  const nowPlayingHere = nowPlaying?.summary.id === d.id
  const movieProgress = progressByVideo.get('')
  const best = streamsView?.streams.find((s) => s.playable)
  const quality = settings?.quickPlay ? streamQuality(best) : null
  const chosen = video ? episodeLabel(video.season, video.episode) : null
  const resumesChosen = !isSeries || resume?.videoId === videoId
  const baseLabel = nowPlayingHere
    ? 'Playing now'
    : resume && resumesChosen
      ? resume.label
      : isSeries
        ? `Play ${chosen ?? ''}`.trim()
        : live
          ? 'Tune in'
          : 'Play'
  const playLabel = quality ? `${baseLabel} · ${quality}` : baseLabel
  const meta = [d.releaseInfo?.trim(), hasRating(d.rating) ? `★ ${d.rating.toFixed(1)}` : null, d.runtime?.trim()].filter((x): x is string => !!x)
  const episodes = seasons.find(([n]) => n === season)?.[1] ?? []

  return (
    <>
      {/* Backdrop header */}
      <div className="relative h-64 overflow-hidden">
        <Art src={d.background ?? d.poster} alt="" fallback="" seed={`${d.mediaType}/${d.id}`} position="object-[50%_22%]" />
        <div aria-hidden="true" className="absolute inset-0 bg-linear-to-t from-panel via-panel/55 to-transparent" />
        <div className="absolute inset-x-0 bottom-0 px-6 pb-4">
          <div className="mb-1 flex flex-wrap items-center gap-2 text-[13px] text-mist">
            {live ? (
              <span className="inline-flex items-center gap-1.5 text-live">
                <Radio className="h-4 w-4" aria-hidden="true" />
                {typeLabel(d.mediaType)}
              </span>
            ) : (
              <span>{typeLabel(d.mediaType)}</span>
            )}
            {meta.map((m) => (
              <span key={m} className="contents">
                <span aria-hidden="true">·</span>
                <span className="tabular-nums">{m}</span>
              </span>
            ))}
            {data.offline && (
              <span className={TAG_WARN}>
                <WifiOff className="h-3 w-3" aria-hidden="true" /> Offline copy
              </span>
            )}
          </div>
          <h2 id="title-dialog-name" className="text-[28px] font-semibold leading-tight text-pearl [text-wrap:balance]">
            {d.name}
          </h2>
        </div>
      </div>

      <div className="space-y-6 px-6 pb-6 pt-2">
        <div className="flex flex-wrap items-center gap-2">
          {target && (
            <button type="button" data-nav className={BTN_PRIMARY} onClick={playMain} disabled={quickBusy}>
              {quickBusy ? <Spinner small /> : <Play className="h-4 w-4 fill-canvas" aria-hidden="true" />}
              {playLabel}
            </button>
          )}
          <button type="button" data-nav className={BTN_GLASS} onClick={toggleFavorite} disabled={favBusy} aria-pressed={data.favorite}>
            {data.favorite ? <Check className="h-4 w-4 text-accent" aria-hidden="true" /> : <Bookmark className="h-4 w-4 text-muted" aria-hidden="true" />}
            {data.favorite ? 'In Library' : 'Add to Library'}
          </button>
          {!isSeries && movieProgress && !movieProgress.completed && movieProgress.positionMs > 0 && (
            <div className="ml-2 flex items-center gap-3 text-xs tabular-nums text-muted">
              <div className="h-0.5 w-28 bg-white/15" aria-hidden="true">
                <div className="h-full bg-accent" style={{ width: `${pct(movieProgress.positionMs, movieProgress.durationMs)}%` }} />
              </div>
              {fmtRemaining(movieProgress.positionMs, movieProgress.durationMs)}
            </div>
          )}
        </div>

        <div className="grid grid-cols-1 gap-6 md:grid-cols-3">
          {d.description ? (
            <p className="text-sm leading-relaxed text-mist md:col-span-2">{d.description}</p>
          ) : (
            <div className="md:col-span-2" />
          )}
          <dl className="space-y-2 text-xs text-muted">
            {d.directors.length > 0 && (
              <div>
                <dt className="inline font-medium text-pearl">{d.directors.length > 1 ? 'Directors: ' : 'Director: '}</dt>
                <dd className="inline">{d.directors.join(', ')}</dd>
              </div>
            )}
            {d.cast.length > 0 && (
              <div>
                <dt className="inline font-medium text-pearl">Cast: </dt>
                <dd className="inline">{d.cast.slice(0, 8).join(', ')}</dd>
              </div>
            )}
            {d.genres.length > 0 && (
              <div>
                <dt className="inline font-medium text-pearl">Genres: </dt>
                <dd className="inline">{d.genres.join(' · ')}</dd>
              </div>
            )}
            {d.runtime && (
              <div className="tabular-nums">
                <dt className="inline font-medium text-pearl">Runtime: </dt>
                <dd className="inline">{d.runtime}</dd>
              </div>
            )}
          </dl>
        </div>

        {isSeries && (
          <section aria-label="Episodes" className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <h3 className="text-sm font-medium text-pearl">
                Episodes <span className="ml-1 text-xs font-normal tabular-nums text-muted">{d.videos.length}</span>
              </h3>
              {seasons.length > 1 && (
                <div role="tablist" aria-label="Seasons" onKeyDown={onTabKeys} className={`${SEGMENTS} max-w-full overflow-x-auto no-scrollbar`}>
                  {seasons.map(([n]) => (
                    <button
                      key={n}
                      type="button"
                      role="tab"
                      data-nav
                      tabIndex={season === n ? 0 : -1}
                      aria-selected={season === n}
                      onClick={() => setSeason(n)}
                      className={`${SEGMENT} shrink-0 ${season === n ? SEGMENT_ON : SEGMENT_IDLE}`}
                    >
                      {n === 0 ? 'Specials' : `Season ${n}`}
                    </button>
                  ))}
                </div>
              )}
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {episodes.map((v) => {
                const p = progressByVideo.get(v.id)
                const selected = v.id === videoId
                const upNext = resume?.videoId === v.id
                return (
                  <button
                    key={v.id}
                    type="button"
                    data-nav
                    aria-pressed={selected}
                    onClick={() => {
                      setVideoId(v.id)
                      window.setTimeout(showStreams, 0)
                    }}
                    className={`relative cursor-pointer overflow-hidden rounded-lg px-3 py-2 text-left transition-colors nimbus-focus ${
                      selected ? 'border border-white/20 bg-active' : 'nimbus-glass hover:bg-white/[0.06]'
                    }`}
                  >
                    <div className={`flex items-center justify-between gap-2 text-xs tabular-nums ${selected ? 'text-mist' : 'text-muted'}`}>
                      <span className="inline-flex items-center gap-1.5">
                        {p?.completed && <Check className="h-4 w-4 text-ok" aria-label="Watched" />}
                        {episodeLabel(v.season, v.episode)?.replace(':', ' ') ?? 'Extra'}
                        {upNext && <span className={TAG_ACCENT}>Up next</span>}
                      </span>
                      {v.released && <span>{fmtDate(v.released)}</span>}
                    </div>
                    <p className="mt-0.5 text-[13px] font-medium text-pearl">{v.title}</p>
                    {v.overview && <p className={`mt-0.5 line-clamp-1 text-xs ${selected ? 'text-mist' : 'text-muted'}`}>{v.overview}</p>}
                    {p && !p.completed && p.positionMs > 0 && (
                      <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-0.5 bg-white/10">
                        <div className="h-full bg-accent" style={{ width: `${pct(p.positionMs, p.durationMs)}%` }} />
                      </div>
                    )}
                  </button>
                )
              })}
            </div>
          </section>
        )}

        {target && (
          <StreamList
            heading={target.label ? `Streams for ${target.label}` : 'Streams'}
            data={streamsView}
            loading={streams.loading || (!streamsView && !streams.error)}
            error={streams.error}
            onRetry={streams.reload}
            progress={progressByVideo.get(target.ref.videoId ?? '')}
            fromStart={fromStart}
            setFromStart={setFromStart}
            busy={busy}
            onPlay={playStream}
          />
        )}
      </div>
    </>
  )
}

function TitleSkeleton() {
  const SKEL = 'bg-white/[0.06]'
  return (
    <div>
      <h2 id="title-dialog-name" className="sr-only">Loading title details</h2>
      <span className="sr-only" role="status">Loading</span>
      <div aria-hidden="true" className={`h-64 ${SKEL}`} />
      <div aria-hidden="true" className="space-y-5 px-6 pb-6 pt-2">
        <div className="flex gap-3">
          <div className={`h-9 w-28 rounded-lg ${SKEL}`} />
          <div className={`h-9 w-36 rounded-lg ${SKEL}`} />
        </div>
        <div className={`h-4 w-full rounded-md ${SKEL}`} />
        <div className={`h-4 w-4/5 rounded-md ${SKEL}`} />
        <div className={`h-16 w-full rounded-lg ${SKEL}`} />
      </div>
    </div>
  )
}
