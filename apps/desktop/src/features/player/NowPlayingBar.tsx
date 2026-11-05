import { Link } from 'react-router-dom'
import { usePlayer, useToast } from '../../app/state'
import { fmtTime, pct } from '../../services/format'
import { Art } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { api } from '../../services/api'
import { skip, stateLabel, togglePause } from './controls'

export function StatePill({ state }: { state: string }) {
  return (
    <span className={`state-pill ${state}`}>
      {state === 'playing' && <span className="eq"><i /><i /><i /></span>}
      {stateLabel(state)}
    </span>
  )
}

export function NowPlayingBar() {
  const { view } = usePlayer()
  const toast = useToast()
  const np = view?.nowPlaying
  if (!view || !np) return null
  const s = view.snapshot
  const fail = (e: unknown) => toast('error', (e as { message?: string })?.message ?? 'Player command failed')
  return (
    <div className="np-bar" role="region" aria-label="Now playing">
      <Link to="/player" className="np-left">
        <div className="np-thumb" style={{ overflow: 'hidden' }}><Art src={np.summary.poster} alt="" fallback="" /></div>
        <div className="np-text">
          <div className="np-title">{np.summary.name}</div>
          <div className="np-sub">
            <StatePill state={s.state} />
            <span>·</span>
            <span>{np.videoTitle ?? np.streamLabel}</span>
          </div>
        </div>
      </Link>
      <div className="np-controls">
        <button className="icon-btn" onClick={() => skip(s, -10_000).catch(fail)} aria-label="Back 10 seconds"><Icon.Back10 /></button>
        <button className="icon-btn main" onClick={() => togglePause(s).catch(fail)} aria-label={s.state === 'paused' ? 'Play' : 'Pause'}>
          {s.state === 'paused' ? <Icon.Play /> : <Icon.Pause />}
        </button>
        <button className="icon-btn" onClick={() => skip(s, 10_000).catch(fail)} aria-label="Forward 10 seconds"><Icon.Fwd10 /></button>
        <button className="icon-btn" onClick={() => api.stop().catch(fail)} aria-label="Stop"><Icon.Stop /></button>
      </div>
      <div className="np-right">
        <span>{fmtTime(s.positionMs)} / {fmtTime(s.durationMs)}</span>
        <Link className="btn sm" to="/player">Controls</Link>
      </div>
      <div className="np-line"><span style={{ width: `${pct(s.positionMs, s.durationMs)}%` }} /></div>
    </div>
  )
}
