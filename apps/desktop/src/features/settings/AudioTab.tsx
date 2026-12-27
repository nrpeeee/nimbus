import type { Settings } from '../../services/types'
import { useAsync } from '../../app/state'
import { api } from '../../services/api'
import { Switch } from '../../components/controls'
import { LangEditor } from './controls'
import { Choice, Group, Row, Select } from './rows'
import { AUDIO_PASSTHROUGH, AUDIO_PROCESSING } from './choices'

export function AudioTab({ settings, update }: { settings: Settings; update: (patch: Partial<Settings>) => Promise<void> }) {
  // Asking the audio system for its devices starts a short-lived player, so it's only done while this tab is open.
  const audioDevices = useAsync(() => api.audioDevices().catch(() => []), [])
  const passthroughActive = settings.audioPassthrough !== 'off'
  return (
    <>
      <Group title="Audio">
        <Row label="Output device" help="Where sound goes. “System default” follows your system default. These audio settings stay on this device and apply to the next video (most also to what's playing).">
          <Select value={settings.audioDevice} onChange={(e) => update({ audioDevice: e.target.value })} aria-label="Audio output device">
            <option value="">System default</option>
            {settings.audioDevice && !(audioDevices.data ?? []).some((d) => d.name === settings.audioDevice) && <option value={settings.audioDevice}>Saved device (not found right now)</option>}
            {(audioDevices.data ?? []).map((d) => <option key={d.name} value={d.name}>{d.description}</option>)}
          </Select>
        </Row>
        <Row
          label="HDMI / Bitstream Passthrough"
          help={AUDIO_PASSTHROUGH.find((p) => p.v === settings.audioPassthrough)?.help}
        >
          <Choice
            label="HDMI / Bitstream Passthrough"
            value={settings.audioPassthrough}
            options={AUDIO_PASSTHROUGH}
            onChange={(v) => update({ audioPassthrough: v })}
          />
        </Row>
        <Row
          label="Mix down to stereo"
          help={
            passthroughActive
              ? 'Automatically bypassed while HDMI / Bitstream passthrough is active so your receiver decodes the raw track.'
              : 'For stereo speakers or headphones: surround tracks are folded into two channels instead of leaving dialogue too quiet.'
          }
        >
          <Switch checked={settings.audioDownmix} onChange={(v) => update({ audioDownmix: v })} label="Mix down to stereo" />
        </Row>
        <Row
          label="Volume leveling"
          help={
            passthroughActive
              ? 'Automatically bypassed while HDMI / Bitstream passthrough is active so PCM filters do not alter the bitstream.'
              : AUDIO_PROCESSING.find((a) => a.v === settings.audioProcessing)?.help
          }
        >
          <Choice label="Volume leveling" value={settings.audioProcessing} options={AUDIO_PROCESSING} onChange={(v) => update({ audioProcessing: v })} />
        </Row>
        <Row label="Audio out of sync?" help="While a video plays, open the audio and subtitles menu and use Audio delay to shift the sound in 50 ms steps. It resets for each video." />
      </Group>
      <Group title="Languages">
        <Row top label="Audio languages" help="Two-letter codes, most preferred first. Used for ranking sources and picking the audio track.">
          <LangEditor label="audio" value={settings.audioLanguages} onChange={(v) => update({ audioLanguages: v })} />
        </Row>
      </Group>
    </>
  )
}
