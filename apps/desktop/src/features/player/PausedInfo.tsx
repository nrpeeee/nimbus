import type { NowPlayingInfo } from '../../services/types'
import { useDetails } from '../../services/detailsCache'
import { ImdbBadge } from '../home/heroParts'

/**
 * What shows over the dimmed video while playback is paused: "You're watching", the title, its year and IMDb score,
 * the episode for a series, and a two-line synopsis (the episode's own when the add-on has one). All from the title's
 * details; nothing is shown that the add-on didn't send.
 */
export function PausedInfo({ np }: { np: NowPlayingInfo }) {
  const details = useDetails(np.summary)
  const d = details.data?.details
  const video = np.videoId ? d?.videos.find((v) => v.id === np.videoId) : undefined
  const isSeries = np.summary.mediaType === 'series'
  const episodeTitle = video?.title ?? np.videoTitle
  const episodeLine = isSeries && episodeTitle
    ? video?.episode != null
      ? `${video.season != null && video.season > 0 ? `Season ${video.season}, ` : ''}Episode ${video.episode}: ${episodeTitle}`
      : episodeTitle
    : null
  const synopsis = (isSeries ? video?.overview : null) || d?.description || np.summary.description
  const year = d?.releaseInfo ?? np.summary.releaseInfo
  const rating = d?.rating ?? np.summary.rating
  return (
    <section className="vo-paused-info" aria-label="Paused">
      <div className="vpi-kicker">You’re watching</div>
      <h2 className="vpi-title">{np.summary.name}</h2>
      {(year || rating) && (
        <div className="vpi-meta">
          <ImdbBadge rating={rating} compact />
          {year && <span>{year}</span>}
        </div>
      )}
      {episodeLine && <div className="vpi-episode">{episodeLine}</div>}
      {synopsis && <p className="vpi-synopsis">{synopsis}</p>}
    </section>
  )
}
