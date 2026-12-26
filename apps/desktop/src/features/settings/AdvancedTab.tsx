import { X } from 'lucide-react'
import { useAsync, useToast } from '../../app/state'
import { api } from '../../services/api'
import { fmtDate } from '../../services/format'
import type { Settings } from '../../services/types'
import { Switch } from '../../components/controls'
import { BTN_GLASS_SM } from '../../components/glass'
import { CACHE_SIZES, RESUME_WAITS, TIMEOUTS, TORRENT_CACHE_BUDGETS } from './choices'
import { hdrStatus, hdrWarning } from './hdr'
import { Choice, Group, KBD, Row, Select, TAG_WARN } from './rows'

const QUALITY = [
  { v: 'fast', label: 'Fast' },
  { v: 'balanced', label: 'Balanced' },
  { v: 'high', label: 'High' },
] as const
const CACHE = CACHE_SIZES.map((n) => ({ v: n, label: String(n) }))
const WAITS = RESUME_WAITS.map((n) => ({ v: n, label: `${n} s` }))
const GIVE_UP = TIMEOUTS.map((n) => ({ v: n, label: `${n} s` }))

export function RefreshRateMatchingRow({
  supported,
  checked,
  onChange,
}: {
  supported: boolean
  checked: boolean
  onChange: (v: boolean) => void
}) {
  if (!supported) return null
  return (
    <Row
      label="Match Display Frame Rate in Fullscreen"
      help="Automatically switches your display refresh rate (23.976 / 24 / 25 / 50 / 59.94 / 60 Hz) to match the video while playing in fullscreen, and restores your desktop refresh rate when exiting. Stays on this device."
    >
      <Switch checked={checked} onChange={onChange} label="Match display frame rate in fullscreen" />
    </Row>
  )
}

export function AdvancedTab({ settings, update }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
}) {
  const toast = useToast()
  // All only asked for while this tab is open.
  const compat = useAsync(() => api.compat().catch(() => []), [])
  const displayHdr = useAsync(() => api.displayHdr().catch(() => null), [])
  const videoChoices = useAsync(() => api.videoChoices().catch(() => null), [])
  const hdrNote = hdrWarning(settings.videoHdrOutput, displayHdr.data)
  const hdrLine = hdrStatus(displayHdr.loading ? undefined : displayHdr.data)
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
        <Row label="Hardware decoder" help="How your graphics card decodes video. “Copy-back” variants are slower but work on more setups. Needs “Hardware decoding” (Playback tab) to be on.">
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
        <RefreshRateMatchingRow
          supported={refreshRateSupported}
          checked={settings.matchFrameRate}
          onChange={(v) => update({ matchFrameRate: v })}
        />
        <Row label="Clean up interlaced video" help="For old TV recordings and DVDs that show comb-like lines on motion. Leave off for normal video.">
          <Switch checked={settings.videoDeinterlace} onChange={(v) => update({ videoDeinterlace: v })} label="Clean up interlaced video" />
        </Row>
        <Row label="Video defaults" help="Put every video choice on this tab back to how it came.">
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

      <Group title="Advanced playback" intro="Buffering and subtitle settings apply to the next video you start (subtitle appearance also applies immediately), and stay on this device.">
        <Row label="Buffer size" help="How much video is kept downloaded ahead of the playhead. Larger rides out slow stretches and VPN hiccups but uses more memory (MiB).">
          <Choice label="Buffer size" value={settings.bufferCacheMib} options={CACHE} onChange={(v) => update({ bufferCacheMib: v })} />
        </Row>
        <Row label="Wait after running dry" help="When the buffer empties, playback waits until this many seconds are ready before resuming. Longer means fewer, longer pauses.">
          <Choice label="Wait after running dry" value={settings.bufferResumeSecs} options={WAITS} onChange={(v) => update({ bufferResumeSecs: v })} />
        </Row>
        <Row label="Give up on a stalled connection after" help="A server that stops answering for this long is treated as failed (and, with automatic source switching on, replaced).">
          <Choice label="Give up on a stalled connection after" value={settings.networkTimeoutSecs} options={GIVE_UP} onChange={(v) => update({ networkTimeoutSecs: v })} />
        </Row>
        <Row label="Max torrent cache budget" help={TORRENT_CACHE_BUDGETS.find((b) => b.v === (settings.torrentCacheBudgetMb ?? null))?.help ?? TORRENT_CACHE_BUDGETS[0]?.help}>
          <Choice label="Max torrent cache budget" value={settings.torrentCacheBudgetMb ?? null} options={TORRENT_CACHE_BUDGETS} onChange={(v) => update({ torrentCacheBudgetMb: v })} />
        </Row>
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
        <Row label="Buffering defaults" help="Put the buffer size, wait after running dry and connection give-up time back to 150 MiB, 4 s and 30 s.">
          <button type="button" className={BTN_GLASS_SM} disabled={bufferIsDefault} onClick={() => update({ bufferCacheMib: 150, bufferResumeSecs: 4, networkTimeoutSecs: 30 })}>
            Reset to defaults
          </button>
        </Row>
      </Group>
    </>
  )
}
