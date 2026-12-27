import { useAsync } from '../../app/state'
import { api } from '../../services/api'
import type { Settings } from '../../services/types'
import { Switch } from '../../components/controls'
import { AUDIO_FORMATS, BITRATE_LIMITS, CODECS, HDR_CHOICES, RESOLUTIONS } from './choices'
import { hdrStatus, hdrWarning } from './hdr'
import { Choice, Group, Row, Select } from './rows'

const QUALITY = [
  { v: 'fast', label: 'Fast' },
  { v: 'balanced', label: 'Balanced' },
  { v: 'high', label: 'High' },
] as const
export function QualityTab({ settings, update }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
}) {
  const displayHdr = useAsync(() => api.displayHdr().catch(() => null), [])
  const videoChoices = useAsync(() => api.videoChoices().catch(() => null), [])
  const hdrNote = hdrWarning(settings.videoHdrOutput, displayHdr.data)
  const hdrLine = hdrStatus(displayHdr.loading ? undefined : displayHdr.data)
  return (
    <>
      <Group title="Source quality" intro="Which sources rank first.">
        <Row label="Preferred resolution" help="Sources closest to this rank first. Higher isn't automatically better: bigger files need more bandwidth.">
          <Choice label="Preferred resolution" value={settings.preferredResolution} options={RESOLUTIONS} onChange={(v) => update({ preferredResolution: v })} />
        </Row>
        <Row label="Preferred codec" help="When sources offer a choice, this codec ranks higher. AV1 and HEVC are smaller for the same quality but need a newer GPU to decode smoothly.">
          <Choice label="Preferred codec" value={settings.preferredCodec} options={CODECS} onChange={(v) => update({ preferredCodec: v })} />
        </Row>
        <Row label="HDR" help={HDR_CHOICES.find((h) => h.v === settings.hdrPreference)?.help}>
          <Choice label="HDR" value={settings.hdrPreference} options={HDR_CHOICES} onChange={(v) => update({ hdrPreference: v })} />
        </Row>
        <Row label="Audio format" help={AUDIO_FORMATS.find((a) => a.v === settings.audioFormat)?.help}>
          <Choice label="Audio format" value={settings.audioFormat} options={AUDIO_FORMATS} onChange={(v) => update({ audioFormat: v })} />
        </Row>
        <Row label="Highest bitrate (Mbit/s)" help="Sources that need more than this rank far down. It's estimated from file size and running time, so it applies when both are known.">
          <Choice label="Highest bitrate" value={settings.maxBitrateMbps} options={BITRATE_LIMITS} onChange={(v) => update({ maxBitrateMbps: v })} />
        </Row>
      </Group>
      <Group title="Picture" intro="How video is drawn. Stays on this device.">
        <Row label="Picture quality" help="Balanced is the player's own default. High scales more carefully and smooths color banding, using more GPU. Fast saves GPU on weak hardware. Applies to the video playing now too.">
          <Choice label="Picture quality" value={settings.videoQuality} options={QUALITY} onChange={(v) => update({ videoQuality: v })} />
        </Row>
        <Row label="HDR on a normal screen" help="How bright HDR highlights are squeezed when your screen can't show HDR. Automatic is fine; try Mobius or BT.2390 if highlights look blown out or dull.">
          <Select value={settings.videoToneMapping} onChange={(e) => update({ videoToneMapping: e.target.value })} aria-label="HDR tone-mapping">
            {(videoChoices.data?.toneMappings ?? [{ value: 'auto', label: 'Automatic' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
          </Select>
        </Row>
        <Row
          label="HDR output (experimental)"
          help={
            <>
              Send HDR video to your screen as real HDR instead of converting it to SDR. Needs HDR turned on for your display in Windows settings (Settings → System → Display → HDR) and a screen that supports it. Works for HDR10; Dolby Vision plays as its HDR10 base. If the picture turns green, washed out or the screen flickers, switch this off. Applies to the next video.
              {hdrLine && <span className="mt-1.5 block text-mist">{hdrLine}</span>}
              {hdrNote && <span role="status" className="mt-1.5 block text-warn">{hdrNote}</span>}
            </>
          }
        >
          <Switch checked={settings.videoHdrOutput} onChange={(v) => update({ videoHdrOutput: v })} label="HDR output" />
        </Row>
        <Row label="Clean up interlaced video" help="For old TV recordings and DVDs that show comb-like lines on motion. Leave off for normal video.">
          <Switch checked={settings.videoDeinterlace} onChange={(v) => update({ videoDeinterlace: v })} label="Clean up interlaced video" />
        </Row>
      </Group>
    </>
  )
}
