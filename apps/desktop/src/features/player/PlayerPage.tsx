// The controls page, for when the video plays in its own window: what is playing, and the same transport and panels
// as the overlay drawn over embedded video.
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { AppWindow, Square } from 'lucide-react'
import { artUrl } from '../../services/artwork'
import { titleHref } from '../../services/format'
import { usePlayer } from '../../app/state'
import { usePlayerFail } from './usePlayerFail'
import { Art, Empty, Notice } from '../../components/ui'
import { BTN_PRIMARY, TAG } from '../../components/glass'
import { BTN_DANGER_GLASS_SM } from '../settings/rows'
import { StatePill } from './NowPlayingBar'
import { UpNext } from './UpNext'
import { SkipChapterPill } from './SkipChapterPill'
import { NetMeter } from './NetMeter'
import { QualityPicker } from './QualityPicker'
import { CastPicker } from './CastPicker'
import { castAvailable, useCast } from './cast'
import { stopPlayback } from './controls'
import { EpisodesPanel, InfoPanel, TracksPanel } from './panels'
import { ControlBar, type PlayerPanel } from './ControlBar'
import { pill } from './parts'
import { useNextEpisode } from './useNextEpisode'
import { useHotkeys } from './useHotkeys'

export function PlayerPage() {
  const { view } = usePlayer()
  const fail = usePlayerFail()
  const s = view?.snapshot
  const np = view?.nowPlaying
  const next = useNextEpisode(np)
  const [panel, setPanel] = useState<PlayerPanel>(null)
  const { active: casting } = useCast()
  const toggle = (p: Exclude<PlayerPanel, null>) => setPanel((cur) => (cur === p ? null : p))

  useHotkeys({ s, chapters: view?.chapters ?? s?.chapters, fail, page: true, onInfo: () => toggle('info'), onNext: next.hasNext ? next.goNext : undefined })

  if (!view || !np || !s)
    return (
      <div>
        <h1 className="sr-only">Player</h1>
        <Empty title="Nothing is playing" action={<Link className={BTN_PRIMARY} to="/">Browse</Link>}>
          Pick something from your library or a catalog. Video opens in its own player window and you can control it from here.
        </Empty>
      </div>
    )

  const close = () => setPanel(null)
  const panelPos = 'absolute bottom-full right-4 mb-3'
  const series = np.summary.mediaType === 'series' && !!np.videoId
  const backdrop = np.summary.poster ? `url("${artUrl(np.summary.poster).replace(/["\\]/g, encodeURIComponent)}")` : undefined

  return (
    <div className="space-y-4 pb-8">
      <section className="relative -mx-6 -mt-6 flex min-h-[260px] items-end overflow-hidden bg-panel">
        {backdrop && <div aria-hidden="true" className="absolute inset-0 scale-110 bg-cover bg-center opacity-50 blur-2xl" style={{ backgroundImage: backdrop }} />}
        <div aria-hidden="true" className="absolute inset-0 bg-gradient-to-t from-canvas via-canvas/70 to-canvas/20" />
        <div className="relative flex w-full flex-wrap items-end gap-5 p-6">
          <div className="relative aspect-[2/3] w-28 flex-none overflow-hidden rounded-lg">
            <Art src={np.summary.poster} alt={np.summary.name} seed={np.summary.id} />
          </div>
          <div className="min-w-0 flex-1 space-y-2">
            <StatePill state={s.state} />
            <h1 className="text-2xl font-semibold text-pearl">
              <Link to={titleHref(np.summary.mediaType, np.summary.id, np.summary.providerId)} className="rounded-lg hover:underline nimbus-focus">
                {np.summary.name}
              </Link>
            </h1>
            <div className="flex flex-wrap items-center gap-2 text-sm text-mist">
              {np.videoTitle && <span>{np.videoTitle}</span>}
              <span className={TAG}>{np.streamLabel}</span>
              <span className="text-muted">{np.providerName}</span>
              <NetMeter s={s} always={false} />
            </div>
            <p className="flex items-center gap-2 text-xs text-muted">
              <AppWindow className="h-4 w-4" aria-hidden="true" /> Video plays in the player window. Space pauses, ← → skip 10s.
            </p>
          </div>
          <div className="flex-none">
            {series ? (
              <button type="button" onClick={() => toggle('episodes')} aria-expanded={panel === 'episodes'} className={pill(panel === 'episodes')}>
                Episodes
              </button>
            ) : null}
          </div>
        </div>
      </section>

      {s.error && <Notice kind="error" title="Playback problem">{s.error}</Notice>}
      <UpNext view={view} suspended={!!panel} className="fixed bottom-28 right-6 z-40" />
      <SkipChapterPill
        chapters={view.chapters ?? s.chapters}
        positionMs={s.positionMs}
        durationMs={s.durationMs}
        next={next}
        fail={fail}
        suspended={!!panel}
        className="fixed bottom-28 left-6 z-40"
      />

      <section aria-label="Playback controls" className="relative space-y-3 rounded-xl p-4 nimbus-glass">
        {panel === 'info' && <InfoPanel np={np} s={s} onClose={close} className={panelPos} />}
        {panel === 'sources' && <QualityPicker np={np} positionMs={s.positionMs} onClose={close} fail={fail} controlsProps={{}} className={panelPos} />}
        {panel === 'cast' && <CastPicker np={np} positionMs={s.positionMs} onClose={close} fail={fail} controlsProps={{}} className={panelPos} />}
        {panel === 'tracks' && <TracksPanel s={s} onClose={close} fail={fail} className={panelPos} allowFiles={false} />}
        {panel === 'episodes' && <EpisodesPanel np={np} onClose={close} fail={fail} className={panelPos} />}
        <ControlBar
          s={s}
          np={np}
          fail={fail}
          next={next}
          panel={panel}
          onPanel={toggle}
          showValue
          castAvailable={castAvailable}
          castLabel={casting ? `Casting to ${casting.device.friendlyName}` : undefined}
          extra={
            <button
              type="button"
              onClick={() => stopPlayback().catch(fail)}
              className={`${BTN_DANGER_GLASS_SM} ml-1`}
            >
              <Square className="h-4 w-4 fill-current" aria-hidden="true" /> Stop
            </button>
          }
        />
      </section>
    </div>
  )
}
