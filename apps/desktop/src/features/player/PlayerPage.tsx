// The controls page, for when the video plays in its own window: what is playing, and the same transport and panels
// as the overlay drawn over embedded video.
import { useCallback, useState } from 'react'
import { Link } from 'react-router-dom'
import { AppWindow, Square } from 'lucide-react'
import { api } from '../../services/api'
import { artUrl } from '../../services/artwork'
import { titleHref } from '../../services/format'
import { usePlayer, useToast } from '../../app/state'
import { Art, Empty, Notice } from '../../components/ui'
import { BTN_PRIMARY } from '../../components/glass'
import { StatePill } from './NowPlayingBar'
import { UpNext } from './UpNext'
import { NetMeter } from './NetMeter'
import { QualityPicker } from './QualityPicker'
import { CastPicker } from './CastPicker'
import { castAvailable, useCast } from './cast'
import { EpisodesPanel, InfoPanel, TracksPanel } from './panels'
import { ControlBar, type PlayerPanel } from './ControlBar'
import { pill } from './parts'
import { useNextEpisode } from './useNextEpisode'
import { useHotkeys } from './useHotkeys'

export function PlayerPage() {
  const { view } = usePlayer()
  const toast = useToast()
  // Stable, because the cast menu searches for devices again whenever this changes.
  const fail = useCallback((e: unknown) => toast('error', (e as { message?: string })?.message ?? 'Player command failed'), [toast])
  const s = view?.snapshot
  const np = view?.nowPlaying
  const next = useNextEpisode(np)
  const [panel, setPanel] = useState<PlayerPanel>(null)
  const { active: casting } = useCast()
  const toggle = (p: Exclude<PlayerPanel, null>) => setPanel((cur) => (cur === p ? null : p))

  useHotkeys({ s, fail, page: true, onInfo: () => toggle('info'), onNext: next.hasNext ? next.goNext : undefined })

  if (!view || !np || !s)
    return (
      <div className="pt-20">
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
    <div className="space-y-5 pb-14 pt-20">
      <section className="relative flex min-h-[300px] items-end overflow-hidden rounded-[22px] border border-white/[0.06] bg-panel">
        {backdrop && <div aria-hidden="true" className="absolute inset-0 scale-110 bg-cover bg-center opacity-50 blur-2xl" style={{ backgroundImage: backdrop }} />}
        <div aria-hidden="true" className="absolute inset-0 bg-gradient-to-t from-canvas via-canvas/70 to-canvas/20" />
        <div className="relative flex w-full flex-wrap items-end gap-6 p-6 sm:p-8">
          <div className="relative aspect-[2/3] w-28 flex-none overflow-hidden rounded-xl shadow-[0_20px_50px_rgba(0,0,0,0.6)] sm:w-36">
            <Art src={np.summary.poster} alt={np.summary.name} seed={np.summary.id} />
          </div>
          <div className="min-w-0 flex-1 space-y-2">
            <StatePill state={s.state} />
            <h1 className="font-display text-3xl font-bold tracking-tight text-pearl sm:text-4xl">
              <Link to={titleHref(np.summary.mediaType, np.summary.id, np.summary.providerId)} className="rounded-lg hover:underline nimbus-focus">
                {np.summary.name}
              </Link>
            </h1>
            <div className="flex flex-wrap items-center gap-2 text-sm text-mist">
              {np.videoTitle && <span>{np.videoTitle}</span>}
              <span className="rounded-md border border-celeste/40 bg-celeste/15 px-1.5 py-0.5 text-[11px] font-semibold text-celeste-soft">{np.streamLabel}</span>
              <span className="text-muted">{np.providerName}</span>
              <NetMeter s={s} always={false} />
            </div>
            <p className="flex items-center gap-2 text-xs text-muted">
              <AppWindow className="h-3.5 w-3.5" aria-hidden="true" /> Video plays in the player window. Space pauses, ← → skip 10s.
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
      {!panel && <UpNext view={view} className="fixed bottom-28 right-5 z-40 lg:right-10" />}

      <section aria-label="Playback controls" className="relative space-y-3.5 rounded-[18px] p-5 nimbus-glass">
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
              onClick={() => api.stop().catch(fail)}
              className="ml-1 inline-flex cursor-pointer items-center gap-2 rounded-xl border border-danger/40 bg-danger/10 px-3.5 py-2 text-xs font-semibold text-danger transition-colors hover:bg-danger/20 nimbus-focus"
            >
              <Square className="h-3.5 w-3.5 fill-current" aria-hidden="true" /> Stop
            </button>
          }
        />
      </section>
    </div>
  )
}
