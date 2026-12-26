// The player's cast menu: Nimbus Connect screens (zero-URL handoff) alongside Chromecasts on the network.
import { useEffect, useState, type HTMLAttributes } from 'react'
import { castService, type CastDevice } from '../../services/cast'
import { api } from '../../services/api'
import type { ConnectTarget, NowPlayingInfo } from '../../services/types'
import { fmtTime } from '../../services/format'
import { useBusyToast, usePlayer } from '../../app/state'
import { Spinner } from '../../components/ui'
import { MonitorSmartphone, Pause, Play } from 'lucide-react'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM } from '../../components/glass'
import { TextField } from '../../components/controls'
import { Option, Panel, PBTN, SkipTenIcon } from './parts'
import { castErrorMessage, castPosition, castTo, startDiscovery, stopCasting, stopDiscovery, useCast } from './cast'
import { attachConnectEvents, handoffToNimbus, refreshConnectDevices, useConnect } from './connect'

export function CastPicker({ np, positionMs, onClose, fail, controlsProps, className }: {
  np: NowPlayingInfo
  positionMs: number
  onClose: () => void
  fail: (e: unknown) => void
  controlsProps: HTMLAttributes<HTMLElement>
  className?: string
}) {
  const { devices, active } = useCast()
  const { devices: nimbusDevices } = useConnect()
  const { view } = usePlayer()
  const [busy, setBusy] = useState<string | null>(null)
  const [pairingId, setPairingId] = useState<string | null>(null)
  const [pairCode, setPairCode] = useState('')
  useBusyToast(!!busy, "Connecting… TVs can't play every format, so some videos won't start.")
  const [searching, setSearching] = useState(true)

  // Look for Chromecasts and Nimbus Connect peers while the menu is open.
  useEffect(() => {
    let live = true
    attachConnectEvents()
    void refreshConnectDevices()
    startDiscovery()
      .catch((e) => live && fail({ message: castErrorMessage(e) }))
      .finally(() => live && setSearching(false))
    return () => {
      live = false
      stopDiscovery()
    }
  }, [fail])

  const pickCast = async (d: CastDevice) => {
    if (busy) return
    setBusy(d.id)
    try {
      await castTo(d, np, positionMs)
    } catch (e) {
      fail({ message: castErrorMessage(e) })
    }
    setBusy(null)
  }

  const pickNimbus = async (d: ConnectTarget) => {
    if (busy) return
    if (!d.paired && d.lanReachable && !d.syncOnline) {
      setPairingId(d.deviceId)
      setPairCode('')
      return
    }
    setBusy(d.deviceId)
    try {
      const snap = view?.snapshot ?? {
        state: 'playing',
        positionMs,
        durationMs: 0,
        tracks: [],
        volume: 100,
        muted: false,
        subtitleDelayMs: 0,
        audioDelayMs: 0,
        netBytesPerSec: 0,
        bufferedMs: 0,
      }
      await handoffToNimbus(d, np, snap)
      onClose()
    } catch (e) {
      fail(e)
    }
    setBusy(null)
  }

  const confirmPair = async (deviceId: string) => {
    const code = pairCode.trim()
    if (code.length !== 6) {
      fail({ message: 'Enter the 6-digit pairing code shown on the TV.' })
      return
    }
    setBusy(deviceId)
    try {
      await api.connectPairConfirm(deviceId, code)
      setPairingId(null)
      setPairCode('')
      await refreshConnectDevices()
    } catch (e) {
      fail(e)
    }
    setBusy(null)
  }

  if (active) return <Controls active={active} fail={fail} controlsProps={controlsProps} onClose={onClose} className={className} />

  const empty = devices.length === 0 && nimbusDevices.length === 0

  return (
    <Panel title="Cast & Connect" label="Cast or hand off to a device" onClose={onClose} className={className} {...controlsProps}>
      {empty && (
        <p className="flex items-center gap-2 text-xs leading-relaxed text-muted">
          {searching ? <><Spinner small /> Looking for devices…</> : 'No Nimbus screens or Chromecasts found yet. Make sure both devices are on the same network.'}
        </p>
      )}
      {nimbusDevices.length > 0 && (
        <div className="space-y-1.5">
          <p className="text-[11px] font-medium text-muted">Nimbus screens</p>
          {nimbusDevices.map((d) => {
            const sub = [
              d.platform,
              d.lanReachable ? 'LAN' : null,
              d.syncOnline ? 'Sync' : null,
              d.paired ? 'Paired' : 'Pair required',
            ].filter(Boolean).join(' · ')
            return (
              <div key={d.deviceId} className="space-y-1.5">
                <Option
                  onClick={() => void pickNimbus(d)}
                  disabled={!!busy && busy !== d.deviceId}
                  aside={busy === d.deviceId ? <Spinner small /> : <MonitorSmartphone className="h-3.5 w-3.5 text-accent" aria-hidden="true" />}
                >
                  <span className="block text-xs font-medium text-pearl">{d.deviceName}</span>
                  <span className="block truncate text-[11px] text-muted">{sub}</span>
                </Option>
                {pairingId === d.deviceId && (
                  <form
                    className="flex items-center gap-2 rounded-lg border border-white/[0.08] bg-white/[0.04] p-2"
                    onSubmit={(e) => {
                      e.preventDefault()
                      void confirmPair(d.deviceId)
                    }}
                  >
                    <TextField
                      value={pairCode}
                      onChange={(e) => setPairCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
                      placeholder="6-digit code"
                      aria-label="6-digit pairing code"
                      className="h-8 flex-1 text-center font-mono tracking-widest"
                    />
                    <button type="submit" className={BTN_PRIMARY_SM} disabled={busy === d.deviceId || pairCode.length !== 6}>
                      Pair
                    </button>
                  </form>
                )}
              </div>
            )
          })}
        </div>
      )}
      {devices.length > 0 && (
        <div className="space-y-1.5">
          {nimbusDevices.length > 0 && <p className="pt-1 text-[11px] font-medium text-muted">Chromecast</p>}
          {devices.map((d) => (
            <Option key={d.id} onClick={() => void pickCast(d)} disabled={!!busy && busy !== d.id} aside={busy === d.id ? <Spinner small /> : undefined}>
              <span className="block text-xs font-medium text-pearl">{d.friendlyName}</span>
              <span className="block truncate text-[11px] text-muted">{d.modelName}</span>
            </Option>
          ))}
        </div>
      )}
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
        <button type="button" className={`${PBTN} h-9 w-9 rounded-full bg-pearl text-canvas! hover:bg-white!`} onClick={() => run(playing ? castService.pause() : castService.play())} aria-label={playing ? 'Pause' : 'Play'}>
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
