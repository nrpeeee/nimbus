// The design's bottom transport: full-width seek bar, then play / next / ±10 s / volume / time on the left and the
// panel buttons on the right. Shared by the overlay over the video and the controls page.
import type { ReactNode } from 'react'
import { Captions, Cast, Info, Pause, Play, Radio, SkipForward, SlidersHorizontal } from 'lucide-react'
import { fmtTime } from '../../services/format'
import type { NowPlayingInfo, PlayerSnapshot } from '../../services/types'
import { Spinner } from '../../components/ui'
import { isLiveType } from '../discover/useCatalog'
import { shownSnapshot, useCast } from './cast'
import { skip, togglePause } from './controls'
import { PBTN, PBTN_ON, PICON, SeekBar, SkipTenIcon, VolumeControl } from './parts'

export type PlayerPanel = 'episodes' | 'info' | 'sources' | 'cast' | 'tracks' | null

/** Live channels without a known length show “Live” instead of a clock and a seek bar. */
export const isLiveNow = (np: NowPlayingInfo, s: PlayerSnapshot) => isLiveType(np.summary.mediaType) && s.durationMs <= 0

/** Centered title with the episode, source and extension under it. */
export function PlayerTitle({ np, className = '' }: { np: NowPlayingInfo; className?: string }) {
  return (
    <div className={`min-w-0 flex-1 px-2 text-center ${className}`}>
      <h1 className="truncate text-sm font-medium text-pearl">{np.summary.name}</h1>
      <p className="truncate text-xs tabular-nums text-mist">{[np.videoTitle, np.streamLabel, np.providerName].filter(Boolean).join(' · ')}</p>
    </div>
  )
}

export function ControlBar({ s: local, np, fail, next, panel, onPanel, status, extra, castAvailable, castLabel, showValue }: {
  s: PlayerSnapshot
  np: NowPlayingInfo
  fail: (e: unknown) => void
  next: { hasNext: boolean; busy: boolean; goNext: () => void }
  panel: PlayerPanel
  onPanel: (p: Exclude<PlayerPanel, null>) => void
  /** Network badge and state text, before the panel buttons. */
  status?: ReactNode
  /** After the panel buttons (fullscreen, stop). */
  extra?: ReactNode
  castAvailable: boolean
  /** Set while casting, as the cast button's title. */
  castLabel?: string
  showValue?: boolean
}) {
  const casting = useCast().active
  const s = shownSnapshot(local, casting)
  const live = isLiveNow(np, s)
  const paused = s.state === 'paused'
  const btn = (p: Exclude<PlayerPanel, null>, on = false) => `${PBTN} ${panel === p || on ? PBTN_ON : ''}`
  return (
    <>
      {!live && <SeekBar s={s} />}
      <div className="flex items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-1.5 sm:gap-2">
          <button type="button" className={PBTN} onClick={() => togglePause(s).catch(fail)} aria-label={paused ? 'Play' : 'Pause'} title={paused ? 'Play (Space)' : 'Pause (Space)'}>
            {paused ? <Play className="ml-0.5 h-5 w-5 fill-pearl" aria-hidden="true" /> : <Pause className="h-5 w-5 fill-pearl" aria-hidden="true" />}
          </button>
          {next.hasNext && (
            <button type="button" className={PBTN} onClick={next.goNext} disabled={next.busy} aria-label="Next episode" title={np.nextVideo ? `Next: ${np.nextVideo.title} (Shift+N)` : 'Next episode (Shift+N)'}>
              {next.busy ? <Spinner small /> : <SkipForward className="h-4 w-4 fill-current" aria-hidden="true" />}
            </button>
          )}
          {!live && (
            <>
              <button type="button" className={PBTN} onClick={() => skip(s, -10_000).catch(fail)} aria-label="Back 10 seconds" title="Back 10s (←)">
                <SkipTenIcon direction="back" />
              </button>
              <button type="button" className={PBTN} onClick={() => skip(s, 10_000).catch(fail)} aria-label="Forward 10 seconds" title="Forward 10s (→)">
                <SkipTenIcon direction="forward" />
              </button>
            </>
          )}
          <div className="ml-1 hidden sm:block">
            <VolumeControl volume={s.volume} muted={s.muted} max={casting ? 100 : 130} showValue={showValue} fail={fail} />
          </div>
          {live ? (
            <span className="ml-2 inline-flex items-center gap-1.5 text-xs font-medium text-live">
              <Radio className="h-4 w-4" aria-hidden="true" /> Live
            </span>
          ) : (
            <span className="ml-2 whitespace-nowrap text-xs font-medium tabular-nums text-mist">
              {fmtTime(s.positionMs)} / {fmtTime(s.durationMs)}
            </span>
          )}
        </div>

        <div className="flex flex-none items-center gap-1 sm:gap-1.5">
          <div className="mr-1 hidden items-center gap-2 md:flex">{status}</div>
          <button type="button" className={btn('info')} onClick={() => onPanel('info')} aria-label="Title info and playback stats" aria-expanded={panel === 'info'} title="Info & stats (I)">
            <Info className={PICON} aria-hidden="true" />
          </button>
          <button type="button" className={btn('sources')} onClick={() => onPanel('sources')} aria-label="Quality and sources" aria-expanded={panel === 'sources'} title="Quality & sources">
            <SlidersHorizontal className={PICON} aria-hidden="true" />
          </button>
          {castAvailable && (
            <button type="button" className={btn('cast', !!castLabel)} onClick={() => onPanel('cast')} aria-label="Cast" aria-expanded={panel === 'cast'} title={castLabel ?? 'Cast to a device'}>
              <Cast className={PICON} aria-hidden="true" />
            </button>
          )}
          <button type="button" className={btn('tracks', s.tracks.some((t) => t.kind === 'subtitle' && t.selected))} onClick={() => onPanel('tracks')} aria-label="Audio and subtitles" aria-expanded={panel === 'tracks'} title="Audio & subtitles">
            <Captions className={PICON} aria-hidden="true" />
          </button>
          {extra}
        </div>
      </div>
    </>
  )
}
