import { useAsync, useToast, type AsyncState } from '../../app/state'
import { api } from '../../services/api'
import { fmtDate } from '../../services/format'
import type { CompatEntry, Settings } from '../../services/types'
import * as Icon from '../../components/Icons'
import { CACHE_SIZES, RESUME_WAITS, TIMEOUTS } from './choices'
import { hdrStatus, hdrWarning } from './hdr'

export function AdvancedTab({ settings, update, compat }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
  compat: AsyncState<CompatEntry[]>
}) {
  const toast = useToast()
  // Both are only asked for while this tab is open.
  const displayHdr = useAsync(() => api.displayHdr().catch(() => null), [])
  const videoChoices = useAsync(() => api.videoChoices().catch(() => null), [])
  const hdrNote = hdrWarning(settings.videoHdrOutput, displayHdr.data)
  const hdrLine = hdrStatus(displayHdr.data)
  return (
    <>
      <div className="card set-group">
        <h2>Video</h2>
        <p className="faint" style={{ fontSize: 12.5, margin: '0 0 6px' }}>
          For tuning and troubleshooting. The defaults are right for almost everyone. The decoder, renderer and graphics API apply to the next video; if the picture ever goes blank or green, pick Automatic again or use Reset. Stays on this device.
        </p>
        <div className="set-row">
          <div>
            <div className="label">Hardware decoder</div>
            <div className="help">How your graphics card decodes video. “Copy-back” variants are slower but work on more setups. Needs “Hardware decoding” (Playback tab) to be on.</div>
          </div>
          <div className="ctl">
            <select className="input" value={settings.videoDecoder} onChange={(e) => update({ videoDecoder: e.target.value })} aria-label="Hardware decoder">
              {(videoChoices.data?.decoders ?? [{ value: 'auto-safe', label: 'Automatic (recommended)' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
            </select>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Renderer</div>
            <div className="help">What draws the picture. gpu-next is the newer one; gpu is the classic fallback.</div>
          </div>
          <div className="ctl">
            <select className="input" value={settings.videoRenderer} onChange={(e) => update({ videoRenderer: e.target.value })} aria-label="Video renderer">
              {(videoChoices.data?.renderers ?? [{ value: 'auto', label: 'Automatic' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
            </select>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Graphics API</div>
            <div className="help">The graphics interface the renderer uses. Leave on Automatic unless a driver problem sends you here.</div>
          </div>
          <div className="ctl">
            <select className="input" value={settings.videoGraphicsApi} onChange={(e) => update({ videoGraphicsApi: e.target.value })} aria-label="Graphics API">
              {(videoChoices.data?.graphicsApis ?? [{ value: 'auto', label: 'Automatic' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
            </select>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Picture quality</div>
            <div className="help">Balanced is the player's own default. High scales more carefully and smooths color banding, using more GPU. Fast saves GPU on weak hardware. Applies to the video playing now too.</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {([['fast', 'Fast'], ['balanced', 'Balanced'], ['high', 'High']] as const).map(([v, l]) => (
                <button key={v} className={settings.videoQuality === v ? 'active' : ''} aria-pressed={settings.videoQuality === v} onClick={() => update({ videoQuality: v })}>{l}</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">HDR on a normal screen</div>
            <div className="help">How bright HDR highlights are squeezed when your screen can't show HDR. Automatic is fine; try Mobius or BT.2390 if highlights look blown out or dull.</div>
          </div>
          <div className="ctl">
            <select className="input" value={settings.videoToneMapping} onChange={(e) => update({ videoToneMapping: e.target.value })} aria-label="HDR tone-mapping">
              {(videoChoices.data?.toneMappings ?? [{ value: 'auto', label: 'Automatic' }]).map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
            </select>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">HDR output (experimental)</div>
            <div className="help">Send HDR video to your screen as real HDR instead of converting it to SDR. Needs HDR turned on for your display in Windows settings (Settings → System → Display → HDR) and a screen that supports it. Works for HDR10; Dolby Vision plays as its HDR10 base. If the picture turns green, washed out or the screen flickers, switch this off. Applies to the next video.</div>
            {hdrLine && <div className="help" style={{ marginTop: 6 }}>{hdrLine}</div>}
            {hdrNote && <div className="help" role="status" style={{ color: 'var(--warn, #f5b84b)', marginTop: 6 }}>{hdrNote}</div>}
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.videoHdrOutput} onChange={(e) => update({ videoHdrOutput: e.target.checked })} aria-label="HDR output" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Clean up interlaced video</div>
            <div className="help">For old TV recordings and DVDs that show comb-like lines on motion. Leave off for normal video.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.videoDeinterlace} onChange={(e) => update({ videoDeinterlace: e.target.checked })} aria-label="Clean up interlaced video" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Video defaults</div>
            <div className="help">Put every video choice on this tab back to how it came.</div>
          </div>
          <div className="ctl">
            <button
              className="btn sm"
              onClick={() => update({ videoDecoder: 'auto-safe', videoRenderer: 'auto', videoGraphicsApi: 'auto', videoToneMapping: 'auto', videoDeinterlace: false, videoHdrOutput: false, videoQuality: 'balanced' })}
              disabled={settings.videoDecoder === 'auto-safe' && settings.videoRenderer === 'auto' && settings.videoGraphicsApi === 'auto' && settings.videoToneMapping === 'auto' && !settings.videoDeinterlace && !settings.videoHdrOutput && settings.videoQuality === 'balanced'}
            >
              Reset to defaults
            </button>
          </div>
        </div>
      </div>

      <div className="card set-group">
        <h2>Advanced playback</h2>
        <div className="set-row">
          <div>
            <div className="label">Buffer size</div>
            <div className="help">How much video is kept downloaded ahead of the playhead. Larger rides out slow stretches and VPN hiccups but uses more memory (MiB).</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {CACHE_SIZES.map((n) => (
                <button key={n} className={settings.bufferCacheMib === n ? 'active' : ''} aria-pressed={settings.bufferCacheMib === n} onClick={() => update({ bufferCacheMib: n })}>{n}</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Wait after running dry</div>
            <div className="help">When the buffer empties, playback waits until this many seconds are ready before resuming. Longer means fewer, longer pauses.</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {RESUME_WAITS.map((n) => (
                <button key={n} className={settings.bufferResumeSecs === n ? 'active' : ''} aria-pressed={settings.bufferResumeSecs === n} onClick={() => update({ bufferResumeSecs: n })}>{n} s</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Give up on a stalled connection after</div>
            <div className="help">A server that stops answering for this long is treated as failed (and, with automatic source switching on, replaced).</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {TIMEOUTS.map((n) => (
                <button key={n} className={settings.networkTimeoutSecs === n ? 'active' : ''} aria-pressed={settings.networkTimeoutSecs === n} onClick={() => update({ networkTimeoutSecs: n })}>{n} s</button>
              ))}
            </div>
          </div>
        </div>
        {(compat.data ?? []).length > 0 && (
          <div className="set-row" style={{ alignItems: 'flex-start' }}>
            <div>
              <div className="label">Learned about this device</div>
              <div className="help">Nimbus noticed these didn't play well here, so sources using them rank lower (you can still pick one yourself). Forget one if you've updated your graphics driver or it was a one-off.</div>
            </div>
            <div className="ctl" style={{ flexDirection: 'column', alignItems: 'flex-end' }}>
              {(compat.data ?? []).map((c) => (
                <span key={c.codec} className="chip warn" title={`Seen ${c.times} time${c.times === 1 ? '' : 's'}, last ${fmtDate(c.at)}`}>
                  {c.codec}: {c.reason}
                  <button onClick={() => api.forgetCompat(c.codec).then((left) => compat.setData(left)).catch(() => toast('error', 'Could not update'))} aria-label={`Forget ${c.codec}`} style={{ display: 'grid' }}><Icon.X width={12} /></button>
                </span>
              ))}
            </div>
          </div>
        )}
        <div className="set-row">
          <div>
            <div className="label">Playback statistics</div>
            <div className="help">While a video plays, press <kbd>I</kbd> to see the decoder in use, resolution, bitrate and dropped frames.</div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Buffering defaults</div>
            <div className="help">Put the buffer size, wait after running dry and connection give-up time back to 150 MiB, 4 s and 30 s.</div>
          </div>
          <div className="ctl">
            <button
              className="btn sm"
              onClick={() => update({ bufferCacheMib: 150, bufferResumeSecs: 4, networkTimeoutSecs: 30 })}
              disabled={settings.bufferCacheMib === 150 && settings.bufferResumeSecs === 4 && settings.networkTimeoutSecs === 30}
            >
              Reset to defaults
            </button>
          </div>
        </div>
        <p className="faint" style={{ fontSize: 12.5, margin: '0 0 4px' }}>Buffering and subtitle settings apply to the next video you start (subtitle appearance also applies immediately), and stay on this device.</p>
      </div>
    </>
  )
}
