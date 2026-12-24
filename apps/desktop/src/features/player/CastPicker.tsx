// The player's cast menu: Chromecasts found on the network, and, while casting, controls for the TV.
import { useEffect, useState, type HTMLAttributes } from 'react'
import { castService, type CastDevice } from '../../services/cast'
import type { NowPlayingInfo } from '../../services/types'
import { fmtTime } from '../../services/format'
import { useBusyToast } from '../../app/state'
import { Spinner } from '../../components/ui'
import { Pause, Play } from 'lucide-react'
import { BTN_GHOST_SM, BTN_GLASS_SM } from '../../components/glass'
import { Option, Panel, PBTN, SkipTenIcon } from './parts'
import { castErrorMessage, castPosition, castTo, startDiscovery, stopCasting, stopDiscovery, useCast } from './cast'

export function CastPicker({ np, positionMs, onClose, fail, controlsProps, className }: {
  np: NowPlayingInfo
  positionMs: number
  onClose: () => void
  fail: (e: unknown) => void
  controlsProps: HTMLAttributes<HTMLElement>
  className?: string
}) {
  const { devices, active } = useCast()
  const [busy, setBusy] = useState<string | null>(null)
  useBusyToast(!!busy, "Connecting… TVs can't play every format, so some videos won't start.")
  const [searching, setSearching] = useState(true)

  // Look for devices while the menu is open (not needed once one is chosen).
  useEffect(() => {
    let live = true
    startDiscovery()
      .catch((e) => live && fail({ message: castErrorMessage(e) }))
      .finally(() => live && setSearching(false))
    return () => {
      live = false
      stopDiscovery()
    }
  }, [fail])

  const pick = async (d: CastDevice) => {
    if (busy) return
    setBusy(d.id)
    try {
      await castTo(d, np, positionMs)
    } catch (e) {
      fail({ message: castErrorMessage(e) })
    }
    setBusy(null)
  }

  if (active) return <Controls active={active} fail={fail} controlsProps={controlsProps} onClose={onClose} className={className} />

  return (
    <Panel title="Cast to" label="Cast to a device" onClose={onClose} className={className} {...controlsProps}>
      {devices.length === 0 && (
        <p className="flex items-center gap-2 text-xs leading-relaxed text-muted">
          {searching ? <><Spinner small /> Looking for devices…</> : 'No Chromecast found yet. Your computer and the TV need to be on the same network.'}
        </p>
      )}
      <div className="space-y-1.5">
        {devices.map((d) => (
          <Option key={d.id} onClick={() => pick(d)} disabled={!!busy && busy !== d.id} aside={busy === d.id ? <Spinner small /> : undefined}>
            <span className="block text-xs font-medium text-pearl">{d.friendlyName}</span>
            <span className="block truncate text-[11px] text-muted">{d.modelName}</span>
          </Option>
        ))}
      </div>
    </Panel>
  )
}

function Controls({ active, fail, controlsProps, onClose, className }: {
  active: NonNullable<ReturnType<typeof useCast>['active']>
  fail: (e: unknown) => void
  controlsProps: HTMLAttributes<HTMLElement>
  onClose: () => void
  className?: string
}) {
  const s = active.status
  const playing = s?.playerState === 'PLAYING' || s?.playerState === 'BUFFERING'
  const run = (p: Promise<unknown>) => p.catch((e) => fail({ message: castErrorMessage(e) }))
  const volume = Math.round((s?.volumeLevel ?? 1) * 100)
  return (
    <Panel title={`Casting to ${active.device.friendlyName}`} label="Casting" onClose={onClose} className={className} {...controlsProps}>
      <p className="text-xs tabular-nums text-muted">
        {s ? `${s.playerState[0]}${s.playerState.slice(1).toLowerCase()}` : 'Starting…'}
        {s?.duration ? ` · ${fmtTime(s.currentTime * 1000)} / ${fmtTime(s.duration * 1000)}` : ''}
      </p>
      <div className="flex items-center justify-center gap-2 py-1">
        <button type="button" className={PBTN} onClick={() => run(castService.seek(Math.max(0, castPosition(active) - 10)))} aria-label="Back 10 seconds">
          <SkipTenIcon direction="back" />
        </button>
        <button type="button" className={`${PBTN} h-9 w-9 rounded-full bg-pearl !text-canvas hover:bg-white`} onClick={() => run(playing ? castService.pause() : castService.play())} aria-label={playing ? 'Pause' : 'Play'}>
          {playing ? <Pause className="h-5 w-5 fill-current" aria-hidden="true" /> : <Play className="ml-0.5 h-5 w-5 fill-current" aria-hidden="true" />}
        </button>
        <button type="button" className={PBTN} onClick={() => run(castService.seek(castPosition(active) + 10))} aria-label="Forward 10 seconds">
          <SkipTenIcon direction="forward" />
        </button>
      </div>
      <div className="flex items-center gap-3">
        <button type="button" className={BTN_GHOST_SM} aria-pressed={!!s?.isMuted} onClick={() => run(castService.setVolume(s?.volumeLevel ?? 1, !s?.isMuted))}>
          {s?.isMuted ? 'Unmute TV' : 'Mute TV'}
        </button>
        <input
          type="range"
          min={0}
          max={100}
          step={1}
          value={volume}
          aria-label="TV volume"
          aria-valuetext={`${volume}%${s?.isMuted ? ', muted' : ''}`}
          onChange={(e) => run(castService.setVolume(Number(e.target.value) / 100, false))}
          style={{ background: `linear-gradient(to right, var(--color-pearl) ${volume}%, rgba(255,255,255,0.22) ${volume}%)` }}
          className="h-1 flex-1 cursor-pointer appearance-none rounded-full nimbus-focus [&::-webkit-slider-thumb]:h-3 [&::-webkit-slider-thumb]:w-3 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:bg-pearl"
        />
      </div>
      <div className="flex flex-wrap gap-2 border-t border-white/[0.08] pt-3">
        <button type="button" className={BTN_GLASS_SM} onClick={() => { void stopCasting(true); onClose() }}>Play here instead</button>
        <button
          type="button"
          className="inline-flex h-8 cursor-pointer items-center rounded-lg border border-danger/40 bg-danger/10 px-3 text-[13px] font-medium text-danger transition-colors hover:bg-danger/20 nimbus-focus"
          onClick={() => { void stopCasting(false); onClose() }}
        >
          Stop casting
        </button>
      </div>
    </Panel>
  )
}
