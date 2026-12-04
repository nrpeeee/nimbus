import { useEffect, useMemo, useState } from 'react'
import { api, isAppError } from '../../services/api'
import { getDetails } from '../../services/detailsCache'
import { episodeLabel, resolutionLabel } from '../../services/format'
import type { DetailsView, NowPlayingInfo, StreamsView, Video } from '../../services/types'
import { usePlayerActions, useToast } from '../../app/state'
import { Art, Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { Select } from '../../components/Select'

/**
 * The player's right-hand drawer: the season's episodes for a series (pick one to play it, from the same release
 * group when there is one), or the other sources for a movie.
 */
export function EpisodeDrawer({ np, onClose, controlsProps }: { np: NowPlayingInfo; onClose: () => void; controlsProps: Record<string, unknown> }) {
  const series = np.summary.mediaType === 'series'
  const [view, setView] = useState<DetailsView | null>(null)
  const [sources, setSources] = useState<StreamsView | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [season, setSeason] = useState<number | null>(null)
  const player = usePlayerActions()
  const toast = useToast()

  useEffect(() => {
    let live = true
    if (series) getDetails(np.summary).then((v) => live && setView(v), () => live && setView(null))
    else api.streams({ mediaType: np.summary.mediaType, id: np.summary.id }).then((s) => live && setSources(s), () => live && setSources({ streams: [], failures: [] } as unknown as StreamsView))
    return () => {
      live = false
    }
  }, [series, np.summary])

  const seasons = useMemo(() => {
    const m = new Map<number, Video[]>()
    for (const v of view?.details.videos ?? []) {
      const n = v.season ?? 0
      if (!m.has(n)) m.set(n, [])
      m.get(n)!.push(v)
    }
    return [...m.entries()].sort(([a], [b]) => (a === 0 ? 1 : b === 0 ? -1 : a - b))
  }, [view])
  const current = view?.details.videos.find((v) => v.id === np.videoId)
  const shownSeason = season ?? current?.season ?? seasons[0]?.[0] ?? null
  const episodes = seasons.find(([n]) => n === shownSeason)?.[1] ?? []
  const progress = new Map((view?.progress ?? []).map((p) => [p.key.videoId, p]))

  const playEpisode = async (v: Video) => {
    if (busy) return
    setBusy(v.id)
    try {
      const res = await api.streams({ mediaType: 'series', id: np.summary.id, videoId: v.id })
      const playable = res.streams.filter((x) => x.playable)
      const pick = (np.bingeGroup ? playable.find((x) => x.stream.bingeGroup === np.bingeGroup) : undefined) ?? playable[0]
      if (!pick) toast('error', `No playable source for ${episodeLabel(v.season, v.episode) ?? v.title}`)
      else if (await player.play(pick.id, false)) onClose()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not start that episode')
    } finally {
      setBusy(null)
    }
  }
  const playSource = async (id: string) => {
    if (busy) return
    setBusy(id)
    try {
      if (await player.play(id, false)) onClose()
    } finally {
      setBusy(null)
    }
  }

  return (
    <aside className="vo-drawer" role="dialog" aria-label={series ? 'Episodes' : 'Sources'} {...controlsProps}>
      <div className="vo-drawer-head">
        {series && seasons.length > 1 ? (
          <Select
            className="season-select"
            ariaLabel="Season"
            value={String(shownSeason ?? '')}
            onChange={(v) => setSeason(Number(v))}
            options={seasons.map(([n]) => ({ value: String(n), label: n === 0 ? 'Specials' : `Season ${n}` }))}
          />
        ) : (
          <h2>{series ? (shownSeason ? `Season ${shownSeason}` : 'Episodes') : 'Sources'}</h2>
        )}
        <button className="icon-btn round" onClick={onClose} aria-label="Close"><Icon.X /></button>
      </div>
      <div className="vo-drawer-list">
        {series && !view && <div className="center"><Spinner /></div>}
        {series &&
          episodes.map((v) => {
            const p = progress.get(v.id)
            const playing = v.id === np.videoId
            return (
              <button key={v.id} className={`vo-ep${playing ? ' now' : ''}`} onClick={() => !playing && playEpisode(v)} aria-current={playing ? 'true' : undefined} disabled={busy !== null && busy !== v.id}>
                <span className="vo-ep-thumb">
                  <Art src={v.thumbnail ?? view?.details.background} alt="" fallback="" />
                  {p?.completed && <span className="ep-badge done"><Icon.Check /> Watched</span>}
                  {playing && <span className="ep-badge cont"><Icon.Play /> Playing</span>}
                  {busy === v.id && <span className="vo-ep-busy"><Spinner small /></span>}
                </span>
                <span className="vo-ep-text">
                  <span className="vo-ep-num">{v.episode != null ? `Episode ${v.episode}` : 'Special'}</span>
                  <span className="vo-ep-row">
                    <span className="vo-ep-title">{v.title}</span>
                    {p && p.durationMs > 0 && <span className="vo-ep-dur">{Math.round(p.durationMs / 60000)}m</span>}
                  </span>
                  {v.overview && <span className="vo-ep-desc">{v.overview}</span>}
                </span>
              </button>
            )
          })}
        {!series && !sources && <div className="center"><Spinner /></div>}
        {!series &&
          sources?.streams.filter((x) => x.playable).map((r) => {
            const playing = r.id === np.streamId
            const res = resolutionLabel(r.quality.resolution) ?? 'Source'
            return (
              <button key={r.id} className={`vo-src${playing ? ' now' : ''}`} onClick={() => !playing && playSource(r.id)} aria-current={playing ? 'true' : undefined}>
                <span className="vo-src-res">{busy === r.id ? <Spinner small /> : res}</span>
                <span className="vo-ep-text">
                  <span className="vo-ep-title">{r.stream.providerName}{playing && <span className="ep-badge cont inline"><Icon.Play /> Playing</span>}</span>
                  <span className="vo-ep-desc">{(r.stream.description ?? r.stream.name ?? '').split('\n')[0]}</span>
                </span>
              </button>
            )
          })}
        {!series && sources && sources.streams.filter((x) => x.playable).length === 0 && <p className="muted" style={{ padding: 12 }}>No other playable sources.</p>}
      </div>
    </aside>
  )
}
