// Controls that the page player and the video overlay both show.
import { api } from '../../services/api'
import * as Icon from '../../components/Icons'

/** Mute button and volume slider (0 to 130). `showValue` adds the percentage after the slider. */
export function VolumeControl({ volume, muted, showValue, fail }: {
  volume: number
  muted: boolean
  showValue?: boolean
  fail: (e: unknown) => void
}) {
  return (
    <div className="volume">
      <button className="icon-btn" onClick={() => api.setMuted(!muted).catch(fail)} aria-label={muted ? 'Unmute' : 'Mute'}>
        {muted || volume === 0 ? <Icon.VolumeX /> : <Icon.Volume />}
      </button>
      <input className="slider" type="range" min={0} max={130} step={1} value={Math.round(volume)} aria-label="Volume" onChange={(e) => api.setVolume(Number(e.target.value)).catch(fail)} />
      {showValue && <span className="mono faint" style={{ width: 36 }}>{Math.round(volume)}%</span>}
    </div>
  )
}

/** Subtitle timing: a tenth of a second earlier or later, with an optional reset. */
export function SubtitleDelay({ delayMs, reset, fail }: { delayMs: number; reset?: boolean; fail: (e: unknown) => void }) {
  const set = (ms: number) => api.setSubtitleDelay(ms).catch(fail)
  return (
    <div className="delay">
      <span className="muted">Delay</span>
      <button className="btn sm" onClick={() => set(delayMs - 100)}>−0.1s<span className="sr-only"> subtitles earlier</span></button>
      <span className="val">{(delayMs / 1000).toFixed(1)}s</span>
      <button className="btn sm" onClick={() => set(delayMs + 100)}>+0.1s<span className="sr-only"> subtitles later</span></button>
      {reset && delayMs !== 0 && <button className="btn ghost sm" onClick={() => set(0)}>Reset</button>}
    </div>
  )
}
