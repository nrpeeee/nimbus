import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { Bookmark, Check, Play, Radio, WifiOff, X } from 'lucide-react'
import { api, isAppError } from '../../services/api'
import { episodeLabel, fmtDate, fmtRemaining, pct, typeLabel } from '../../services/format'
import type { MediaType, PlayableRef, Video } from '../../services/types'
import { useAppEvents, useAsync, useBusyToast, usePlaybackSession, usePlayerActions, useSettings, useToast } from '../../app/state'
import { Art, ErrorNotice, Spinner, hasRating } from '../../components/ui'
import { BTN_GLASS, BTN_PRIMARY } from '../../components/glass'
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
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-md animate-[nimbus-fade_.15s_ease_both] sm:p-6"
      onMouseDown={(e) => e.target === e.currentTarget && close()}
    >
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby="title-dialog-name"
        className="relative max-h-[90vh] w-full max-w-4xl overflow-y-auto overscroll-contain rounded-[22px] shadow-[0_32px_90px_rgba(0,0,0,0.85)] nimbus-glass-elevated animate-[nimbus-pop_.2s_cubic-bezier(.2,.7,.2,1)_both]"
      >
        <button
          type="button"
          onClick={close}
          aria-label="Close details"
          className="absolute right-4 top-4 z-20 flex h-9 w-9 cursor-pointer items-center justify-center rounded-full border border-white/15 bg-canvas/80 text-pearl transition-colors hover:bg-canvas nimbus-focus"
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
  const streams = useAsync(() => (target ? api.streams(target.ref) : Promise.resolve(null)), [targetKey])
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
      const res = streams.data ?? (await api.streams(target.ref))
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

  // ?play=1 (the home hero, Continue Watching, Tune In) plays once *this* title's details are loaded.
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
      <div className="p-8 pt-16">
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

  const live = d.mediaType === 'tv' || d.mediaType === 'channel'
  const resume = data.resume
  const nowPlayingHere = nowPlaying?.summary.id === d.id
  const movieProgress = progressByVideo.get('')
  const best = streams.data?.streams.find((s) => s.playable)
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
          ? 'Tune In'
          : 'Play Now'
  const playLabel = quality ? `${baseLabel} · ${quality}` : baseLabel
  const meta = [d.releaseInfo?.trim(), hasRating(d.rating) ? `★ ${d.rating.toFixed(1)}` : null, d.runtime?.trim()].filter((x): x is string => !!x)
  const episodes = seasons.find(([n]) => n === season)?.[1] ?? []

  return (
    <>
      {/* Backdrop header */}
      <div className="relative h-64 overflow-hidden sm:h-80">
        <Art src={d.background ?? d.poster} alt="" fallback="" seed={`${d.mediaType}/${d.id}`} position="object-[50%_22%]" />
        <div aria-hidden="true" className="absolute inset-0 bg-gradient-to-t from-[#0e1018] via-[#0e1018]/55 to-transparent" />
        <div className="absolute inset-x-0 bottom-0 p-6 sm:p-8">
          <div className="mb-2 flex flex-wrap items-center gap-2.5 text-xs font-medium text-muted">
            {live ? (
              <span className="inline-flex items-center gap-1.5 text-[#FF4D4D]">
                <Radio className="h-3.5 w-3.5" aria-hidden="true" />
                {typeLabel(d.mediaType)}
              </span>
            ) : (
              <span className="text-[#F59E0B]">{typeLabel(d.mediaType)}</span>
            )}
            {meta.map((m) => (
              <span key={m} className="contents">
                <span aria-hidden="true">·</span>
                <span className="tabular-nums">{m}</span>
              </span>
            ))}
            {data.offline && (
              <span className="inline-flex items-center gap-1 rounded-md border border-warn/25 bg-warn/10 px-1.5 py-0.5 text-[11px] text-warn">
                <WifiOff className="h-3 w-3" aria-hidden="true" /> Offline copy
              </span>
            )}
          </div>
          <h2 id="title-dialog-name" className="font-display text-3xl font-extrabold tracking-tight text-pearl [text-wrap:balance] sm:text-4xl">
            {d.name}
          </h2>
        </div>
      </div>

      <div className="space-y-7 p-6 sm:p-8">
        <div className="flex flex-wrap items-center gap-3">
          {target && (
            <button type="button" className={BTN_PRIMARY} onClick={playMain} disabled={quickBusy}>
              {quickBusy ? <Spinner small /> : <Play className="h-4 w-4 fill-canvas" aria-hidden="true" />}
              {playLabel}
            </button>
          )}
          <button type="button" className={BTN_GLASS} onClick={toggleFavorite} disabled={favBusy} aria-pressed={data.favorite}>
            {data.favorite ? <Check className="h-4 w-4 text-celeste" aria-hidden="true" /> : <Bookmark className="h-4 w-4 text-muted" aria-hidden="true" />}
            {data.favorite ? 'In Library' : 'Add to Library'}
          </button>
          {!isSeries && movieProgress && !movieProgress.completed && movieProgress.positionMs > 0 && (
            <div className="flex items-center gap-3 text-xs tabular-nums text-muted">
              <div className="h-1 w-28 overflow-hidden rounded-full bg-white/15" aria-hidden="true">
                <div className="h-full bg-celeste" style={{ width: `${pct(movieProgress.positionMs, movieProgress.durationMs)}%` }} />
              </div>
              {fmtRemaining(movieProgress.positionMs, movieProgress.durationMs)}
            </div>
          )}
        </div>

        <div className="grid grid-cols-1 gap-6 md:grid-cols-3">
          {d.description ? (
            <p className="text-sm leading-relaxed text-mist sm:text-base md:col-span-2">{d.description}</p>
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
              <h3 className="font-display text-base font-semibold text-pearl">
                Episodes <span className="text-xs font-normal text-faint">{d.videos.length} total</span>
              </h3>
              {seasons.length > 1 && (
                <div role="tablist" aria-label="Seasons" onKeyDown={onTabKeys} className="flex max-w-full items-center gap-1 overflow-x-auto rounded-xl p-1 no-scrollbar nimbus-glass">
                  {seasons.map(([n]) => (
                    <button
                      key={n}
                      type="button"
                      role="tab"
                      tabIndex={season === n ? 0 : -1}
                      aria-selected={season === n}
                      onClick={() => setSeason(n)}
                      className={`shrink-0 cursor-pointer whitespace-nowrap rounded-lg px-3 py-1.5 text-xs font-medium transition-colors nimbus-focus ${
                        season === n ? 'bg-pearl text-canvas' : 'text-muted hover:text-pearl'
                      }`}
                    >
                      {n === 0 ? 'Specials' : `Season ${n}`}
                    </button>
                  ))}
                </div>
              )}
            </div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              {episodes.map((v) => {
                const p = progressByVideo.get(v.id)
                const selected = v.id === videoId
                const upNext = resume?.videoId === v.id
                return (
                  <button
                    key={v.id}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => {
                      setVideoId(v.id)
                      window.setTimeout(showStreams, 0)
                    }}
                    className={`relative cursor-pointer overflow-hidden rounded-xl p-3.5 text-left transition-colors nimbus-focus ${
                      selected ? 'border border-celeste/60 bg-celeste/15' : 'nimbus-glass hover:bg-white/[0.06]'
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2 text-xs tabular-nums text-muted">
                      <span className="inline-flex items-center gap-1.5">
                        {p?.completed && <Check className="h-3.5 w-3.5 text-ok" aria-label="Watched" />}
                        {episodeLabel(v.season, v.episode)?.replace(':', ' ') ?? 'Extra'}
                        {upNext && <span className="rounded-md bg-celeste/20 px-1.5 py-0.5 text-[10px] font-semibold text-celeste-soft">Up next</span>}
                      </span>
                      {v.released && <span>{fmtDate(v.released)}</span>}
                    </div>
                    <p className="mt-1 text-sm font-semibold text-pearl">{v.title}</p>
                    {v.overview && <p className="mt-0.5 line-clamp-1 text-xs text-muted">{v.overview}</p>}
                    {p && !p.completed && p.positionMs > 0 && (
                      <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-0.5 bg-white/10">
                        <div className="h-full bg-celeste" style={{ width: `${pct(p.positionMs, p.durationMs)}%` }} />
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
            data={streams.data}
            loading={streams.loading}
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
  const SKEL = 'animate-pulse bg-white/[0.06]'
  return (
    <div aria-hidden="true">
      <span className="sr-only" role="status">Loading</span>
      <div className={`h-64 sm:h-80 ${SKEL}`} />
      <div className="space-y-5 p-6 sm:p-8">
        <div className="flex gap-3">
          <div className={`h-11 w-36 rounded-xl ${SKEL}`} />
          <div className={`h-11 w-40 rounded-xl ${SKEL}`} />
        </div>
        <div className={`h-4 w-full rounded-md ${SKEL}`} />
        <div className={`h-4 w-4/5 rounded-md ${SKEL}`} />
        <div className={`h-16 w-full rounded-xl ${SKEL}`} />
      </div>
    </div>
  )
}
