// The player's cast menu: Chromecasts found on the network, and, while casting, controls for the TV.
import { useEffect, useState, type HTMLAttributes } from 'react'
import { castService, type CastDevice } from '../../services/cast'
import type { NowPlayingInfo } from '../../services/types'
import { fmtTime } from '../../services/format'
import { Spinner } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { castErrorMessage, castTo, startDiscovery, stopCasting, stopDiscovery, useCast } from './cast'

export function CastPicker({ np, positionMs, onClose, fail, controlsProps }: {
  np: NowPlayingInfo
  positionMs: number
  onClose: () => void
  fail: (e: unknown) => void
  controlsProps: HTMLAttributes<HTMLElement>
}) {
  const { devices, active } = useCast()
  const [busy, setBusy] = useState<string | null>(null)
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

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      // The picker is on top of the player: this Escape closes it, not what is underneath. The player listens on the
      // window too, so this listener goes first (capture) and keeps the key from reaching it.
      e.stopPropagation()
      onClose()
    }
    window.addEventListener('keydown', h, true)
    return () => window.removeEventListener('keydown', h, true)
  }, [onClose])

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

  if (active) return <Controls active={active} fail={fail} controlsProps={controlsProps} onClose={onClose} />

  return (
    <div className="vo-pop" {...controlsProps} role="dialog" aria-label="Cast to a device">
      <h2><Icon.Cast aria-hidden="true" /> Cast to</h2>
      {devices.length === 0 && (
        <p className="muted" style={{ margin: '4px 10px 8px' }}>
          {searching ? <><Spinner small /> Looking for devices…</> : 'No Chromecast found yet. Your computer and the TV need to be on the same network.'}
        </p>
      )}
      {devices.map((d) => (
        <button key={d.id} className="track-opt" onClick={() => pick(d)} disabled={!!busy && busy !== d.id}>
          <span className="radio" />
          <span className="grow" style={{ minWidth: 0 }}>
            <strong>{d.friendlyName}</strong>
            <span className="faint" style={{ display: 'block', fontSize: 12 }}>{d.modelName}</span>
          </span>
          {busy === d.id && <Spinner small />}
        </button>
      ))}
      {busy && <p className="muted" style={{ margin: '4px 10px 8px', fontSize: 12 }}>Connecting… TVs can't play every format, so some videos won't start.</p>}
    </div>
  )
}

function Controls({ active, fail, controlsProps, onClose }: {
  active: NonNullable<ReturnType<typeof useCast>['active']>
  fail: (e: unknown) => void
  controlsProps: HTMLAttributes<HTMLElement>
  onClose: () => void
}) {
  const s = active.status
  const playing = s?.playerState === 'PLAYING' || s?.playerState === 'BUFFERING'
  const run = (p: Promise<unknown>) => p.catch((e) => fail({ message: castErrorMessage(e) }))
  return (
    <div className="vo-pop" {...controlsProps} role="dialog" aria-label="Casting">
      <h2><Icon.Cast aria-hidden="true" /> Casting to {active.device.friendlyName}</h2>
      <p className="muted" style={{ margin: '4px 10px 8px', fontSize: 12 }}>
        {s ? `${s.playerState[0]}${s.playerState.slice(1).toLowerCase()}` : 'Starting…'}
        {s?.duration ? ` · ${fmtTime(s.currentTime * 1000)}` : ''}
      </p>
      <div className="delay">
        <button className="btn sm" onClick={() => run(castService.seek(Math.max(0, (s?.currentTime ?? 0) - 10)))} aria-label="Back 10 seconds"><Icon.Back10 /></button>
        <button className="btn sm" onClick={() => run(playing ? castService.pause() : castService.play())}>{playing ? 'Pause' : 'Play'}</button>
        <button className="btn sm" onClick={() => run(castService.seek((s?.currentTime ?? 0) + 10))} aria-label="Forward 10 seconds"><Icon.Fwd10 /></button>
      </div>
      <div className="volume" style={{ margin: '10px 10px 4px' }}>
        <button className="icon-btn" onClick={() => run(castService.setVolume(s?.volumeLevel ?? 1, !s?.isMuted))} aria-label={s?.isMuted ? 'Unmute TV' : 'Mute TV'}>
          {s?.isMuted ? <Icon.VolumeX /> : <Icon.Volume />}
        </button>
        <input className="slider" type="range" min={0} max={100} step={1} value={Math.round((s?.volumeLevel ?? 1) * 100)} aria-label="TV volume" onChange={(e) => run(castService.setVolume(Number(e.target.value) / 100, false))} />
      </div>
      <div className="delay" style={{ marginTop: 12 }}>
        <button className="btn sm" onClick={() => { void stopCasting(true); onClose() }}>Play here instead</button>
        <button className="btn danger sm" onClick={() => { void stopCasting(false); onClose() }}>Stop casting</button>
      </div>
    </div>
  )
}
