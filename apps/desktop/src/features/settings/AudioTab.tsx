import type { Settings } from '../../services/types'
import { useAsync } from '../../app/state'
import { api } from '../../services/api'
import { AUDIO_PROCESSING } from './choices'
import { Select } from '../../components/Select'

export function AudioTab({ settings, update }: { settings: Settings; update: (patch: Partial<Settings>) => Promise<void> }) {
  // Asking the audio system for its devices starts a short-lived player, so it's only done while this tab is open.
  const audioDevices = useAsync(() => api.audioDevices().catch(() => []), [])
  return (
    <>
      <div className="card set-group">
        <h2>Audio</h2>
        <div className="set-row">
          <div>
            <div className="label">Output device</div>
            <div className="help">Where sound goes. “System default” follows your system default. These audio settings stay on this device and apply to the next video (most also to what's playing).</div>
          </div>
          <div className="ctl">
            <Select
              value={settings.audioDevice}
              onChange={(v) => update({ audioDevice: v })}
              ariaLabel="Audio output device"
              options={[
                { value: '', label: 'System default' },
                ...(settings.audioDevice && !(audioDevices.data ?? []).some((d) => d.name === settings.audioDevice) ? [{ value: settings.audioDevice, label: 'Saved device (not found right now)' }] : []),
                ...(audioDevices.data ?? []).map((d) => ({ value: d.name, label: d.description })),
              ]}
            />
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Mix down to stereo</div>
            <div className="help">For stereo speakers or headphones: surround tracks are folded into two channels instead of leaving dialogue too quiet.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.audioDownmix} onChange={(e) => update({ audioDownmix: e.target.checked })} aria-label="Mix down to stereo" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Volume leveling</div>
            <div className="help">{AUDIO_PROCESSING.find((a) => a.v === settings.audioProcessing)?.help}</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {AUDIO_PROCESSING.map((a) => (
                <button key={a.v} className={settings.audioProcessing === a.v ? 'active' : ''} aria-pressed={settings.audioProcessing === a.v} onClick={() => update({ audioProcessing: a.v })}>{a.label}</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Audio out of sync?</div>
            <div className="help">While a video plays, open the audio and subtitles menu and use Audio delay to shift the sound in 50 ms steps. It resets for each video.</div>
          </div>
        </div>
      </div>
    </>
  )
}
