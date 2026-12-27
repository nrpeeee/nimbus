import { X } from 'lucide-react'
import { useAsync, useToast } from '../../app/state'
import { api } from '../../services/api'
import { fmtDate } from '../../services/format'
import type { Settings } from '../../services/types'
import { Switch } from '../../components/controls'
import { BTN_GLASS_SM } from '../../components/glass'
import { AllowedHosts } from './AllowedHosts'
import { CACHE_SIZES, RESUME_WAITS, TIMEOUTS } from './choices'
import { Choice, Group, KBD, Row, Select, TAG_WARN } from './rows'

const CACHE = CACHE_SIZES.map((n) => ({ v: n, label: String(n) }))
const WAITS = RESUME_WAITS.map((n) => ({ v: n, label: `${n} s` }))
const GIVE_UP = TIMEOUTS.map((n) => ({ v: n, label: `${n} s` }))

export function AdvancedTab({ settings, update, host, setHost }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
  /** What's typed in the add-a-host box (kept by the page, so it survives looking at another tab). */
  host: string
  setHost: (h: string) => void
}) {
  const toast = useToast()
  // All only asked for while this tab is open.
  const compat = useAsync(() => api.compat().catch(() => []), [])
  const videoChoices = useAsync(() => api.videoChoices().catch(() => null), [])
  const refreshRateSupported = videoChoices.data?.refreshRateMatchingSupported ?? false
  const videoIsDefault =
    settings.videoDecoder === 'auto-safe' && settings.videoRenderer === 'auto' && settings.videoGraphicsApi === 'auto' && settings.videoToneMapping === 'auto' && !settings.videoDeinterlace && !settings.videoHdrOutput && (!refreshRateSupported || !settings.matchFrameRate) && settings.videoQuality === 'balanced'
  const bufferIsDefault = settings.bufferCacheMib === 150 && settings.bufferResumeSecs === 4 && settings.networkTimeoutSecs === 30
  return (
    <>
      <Group
        title="Video"
        intro="For tuning and troubleshooting. The defaults are right for almost everyone. The decoder, renderer and graphics API apply to the next video; if the picture ever goes blank or green, pick Automatic again or use Reset. Stays on this device."
      >
        <Row label="Hardware decoding" help="Uses your GPU to decode video. Turn off if you see green frames or artifacts.">
          <Switch checked={settings.hardwareDecoding} onChange={(v) => update({ hardwareDecoding: v })} label="Hardware decoding" />
        </Row>
        <Row label="Hardware decoder" help="How your graphics card decodes video. “Copy-back” variants are slower but work on more setups. Needs “Hardware decoding” to be on.">
          <Select value={settings.videoDecoder} onChange={(e) => update({ videoDecoder: e.target.value })} aria-label="Hardware decoder">
            {(videoChoices.data?.decoders ?? [{ value: 'auto-safe', label: 'Automatic (recommended)' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
          </Select>
        </Row>
        <Row label="Renderer" help="What draws the picture. gpu-next is the newer one; gpu is the classic fallback.">
          <Select value={settings.videoRenderer} onChange={(e) => update({ videoRenderer: e.target.value })} aria-label="Video renderer">
            {(videoChoices.data?.renderers ?? [{ value: 'auto', label: 'Automatic' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
          </Select>
        </Row>
        <Row label="Graphics API" help="The graphics interface the renderer uses. Leave on Automatic unless a driver problem sends you here.">
          <Select value={settings.videoGraphicsApi} onChange={(e) => update({ videoGraphicsApi: e.target.value })} aria-label="Graphics API">
            {(videoChoices.data?.graphicsApis ?? [{ value: 'auto', label: 'Automatic' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
          </Select>
        </Row>
        <Row label="Video defaults" help="Put the decoder, renderer and graphics API, picture quality, HDR on a normal screen, HDR output and interlace cleanup (Quality tab) and frame rate matching (Playback tab) back to how they came.">
          <button
            type="button"
            className={BTN_GLASS_SM}
            disabled={videoIsDefault}
            onClick={() => update({ videoDecoder: 'auto-safe', videoRenderer: 'auto', videoGraphicsApi: 'auto', videoToneMapping: 'auto', videoDeinterlace: false, videoHdrOutput: false, matchFrameRate: false, videoQuality: 'balanced' })}
          >
            Reset to defaults
          </button>
        </Row>
      </Group>

      <Group title="Buffering" intro="Applies to the next video you start, and stays on this device.">
        <Row label="Buffer size" help="How much video is kept downloaded ahead of the playhead. Larger rides out slow stretches and VPN hiccups but uses more memory (MiB).">
          <Choice label="Buffer size" value={settings.bufferCacheMib} options={CACHE} onChange={(v) => update({ bufferCacheMib: v })} />
        </Row>
        <Row label="Wait after running dry" help="When the buffer empties, playback waits until this many seconds are ready before resuming. Longer means fewer, longer pauses.">
          <Choice label="Wait after running dry" value={settings.bufferResumeSecs} options={WAITS} onChange={(v) => update({ bufferResumeSecs: v })} />
        </Row>
        <Row label="Give up on a stalled connection after" help="A server that stops answering for this long is treated as failed (and, with automatic source switching on, replaced).">
          <Choice label="Give up on a stalled connection after" value={settings.networkTimeoutSecs} options={GIVE_UP} onChange={(v) => update({ networkTimeoutSecs: v })} />
        </Row>
        <Row label="Buffering defaults" help="Put the buffer size, wait after running dry and connection give-up time back to 150 MiB, 4 s and 30 s.">
          <button type="button" className={BTN_GLASS_SM} disabled={bufferIsDefault} onClick={() => update({ bufferCacheMib: 150, bufferResumeSecs: 4, networkTimeoutSecs: 30 })}>
            Reset to defaults
          </button>
        </Row>
      </Group>

      <AllowedHosts host={host} setHost={setHost} />

      <Group title="Troubleshooting">
        {(compat.data ?? []).length > 0 && (
          <Row top label="Learned about this device" help="Nimbus noticed these didn't play well here, so sources using them rank lower (you can still pick one yourself). Forget one if you've updated your graphics driver or it was a one-off.">
            <div className="flex flex-col items-end gap-1.5">
              {(compat.data ?? []).map((c) => (
                <span key={c.codec} className={TAG_WARN} title={`Seen ${c.times} time${c.times === 1 ? '' : 's'}, last ${fmtDate(c.at)}`}>
                  {c.codec}: {c.reason}
                  <button
                    type="button"
                    onClick={() => api.forgetCompat(c.codec).then((left) => compat.setData(left)).catch(() => toast('error', 'Could not update'))}
                    aria-label={`Forget ${c.codec}`}
                    className="cursor-pointer rounded opacity-80 hover:opacity-100 nimbus-focus"
                  >
                    <X className="h-3 w-3" aria-hidden="true" />
                  </button>
                </span>
              ))}
            </div>
          </Row>
        )}
        <Row
          label="Playback statistics"
          help={
            <>
              While a video plays, press <kbd className={KBD}>I</kbd> to see the decoder in use, resolution, bitrate and dropped frames.
            </>
          }
        />
      </Group>
    </>
  )
}
