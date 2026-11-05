import { useEffect, useState } from 'react'
import { ReportDialog } from '../../app/ReportDialog'
import { useSearchParams } from 'react-router-dom'
import type { Update } from '@tauri-apps/plugin-updater'
import { api, inTauri, isAppError } from '../../services/api'
import { fmtClock, fmtDate, langName } from '../../services/format'
import type { AudioProcessing, CodecPreference, HdrPreference, Resolution, Settings, TorrentProfile } from '../../services/types'
import { useAsync, useSettings, useToast } from '../../app/state'
import { Masked } from '../../components/Masked'
import { Loading } from '../../components/ui'
import { onTabKeys } from '../../components/a11y'
import * as Icon from '../../components/Icons'
import { SyncSection } from './SyncSection'
import { ProfilesSection } from './ProfilesSection'
import { hdrStatus, hdrWarning } from './hdr'

const TORRENT_PROFILES: { v: TorrentProfile; label: string; help: string }[] = [
  { v: 'soft', label: 'Soft', help: 'Gentle on your connection: up to 30 peers and about 25 Mbit/s. Good on slow or shared internet; high-bitrate video may stall.' },
  { v: 'standard', label: 'Default', help: 'Up to 80 peers and about 100 Mbit/s. Fine for most streams, including 1080p.' },
  { v: 'fast', label: 'Fast', help: 'Up to 200 peers, no speed cap. Starts faster and holds high bitrates.' },
  { v: 'ultraFast', label: 'Ultra fast', help: 'Up to 500 peers, no speed cap. Uses as much of your connection as it can; other devices may slow down.' },
]

const RESOLUTIONS: { v: Resolution | null; label: string }[] = [
  { v: null, label: 'Any' },
  { v: '480p', label: '480p' },
  { v: '720p', label: '720p' },
  { v: '1080p', label: '1080p' },
  { v: '2160p', label: '4K' },
]

const TABS = [
  { id: 'general', label: 'General' },
  { id: 'playback', label: 'Playback' },
  { id: 'subtitles', label: 'Subtitles' },
  { id: 'audio', label: 'Audio' },
  { id: 'advanced', label: 'Advanced' },
  { id: 'network', label: 'Sync & network' },
  { id: 'about', label: 'About' },
] as const
type TabId = (typeof TABS)[number]['id']

const CODECS: { v: CodecPreference | null; label: string }[] = [
  { v: null, label: 'Any' },
  { v: 'av1', label: 'AV1' },
  { v: 'hevc', label: 'HEVC' },
  { v: 'h264', label: 'H.264' },
]

const HDR_CHOICES: { v: HdrPreference; label: string; help: string }[] = [
  { v: 'any', label: 'Any', help: 'HDR or SDR doesn\'t affect the order.' },
  { v: 'hdr', label: 'HDR', help: 'Sources labelled HDR or Dolby Vision rank higher. Needs a screen that can show HDR.' },
  { v: 'sdr', label: 'SDR', help: 'HDR and Dolby Vision sources rank lower. HDR on a screen that can\'t show it looks washed out.' },
]

const BITRATE_LIMITS: { v: number | null; label: string }[] = [
  { v: null, label: 'No limit' },
  { v: 10, label: '10' },
  { v: 25, label: '25' },
  { v: 50, label: '50' },
  { v: 100, label: '100' },
]

// Common families; the player falls back to its own choice if one isn't installed.
const SUBTITLE_FONTS = ['Arial', 'Segoe UI', 'Verdana', 'Tahoma', 'Trebuchet MS', 'Georgia', 'Times New Roman', 'Courier New']

const SUBTITLE_COLORS: { v: string; label: string }[] = [
  { v: '#FFFFFF', label: 'White' },
  { v: '#FFD400', label: 'Yellow' },
  { v: '#8EE3FF', label: 'Light blue' },
  { v: '#A6F5A6', label: 'Light green' },
  { v: '#FFB3B3', label: 'Pink' },
]

const AUDIO_PROCESSING: { v: AudioProcessing; label: string; help: string }[] = [
  { v: 'off', label: 'Off', help: 'Sound is played as it comes.' },
  { v: 'normalize', label: 'Even out', help: 'Evens out loud and quiet stretches so dialogue and action sit closer together.' },
  { v: 'night', label: 'Night mode', help: 'Strong compression with a limiter: explosions stay down, whispers stay audible. Good late at night.' },
]

const CACHE_SIZES = [50, 150, 300, 600, 1200]
const RESUME_WAITS = [2, 4, 8, 15]
const TIMEOUTS = [15, 30, 60, 90]

/** A slider that only saves when it is let go, so dragging it doesn't write settings on every pixel. */
function RangeField({ value, min, max, step = 1, format, onCommit, label }: {
  value: number
  min: number
  max: number
  step?: number
  format: (n: number) => string
  onCommit: (n: number) => void
  label: string
}) {
  const [draft, setDraft] = useState(value)
  useEffect(() => setDraft(value), [value])
  const commit = () => draft !== value && onCommit(draft)
  return (
    <div className="range-field">
      <input
        className="slider"
        type="range"
        min={min}
        max={max}
        step={step}
        value={draft}
        aria-label={label}
        onChange={(e) => setDraft(Number(e.target.value))}
        onPointerUp={commit}
        onKeyUp={commit}
        onBlur={commit}
      />
      <span className="val">{format(draft)}</span>
    </div>
  )
}

/** The end of a path, `…\\diagnostics\\nimbus-report-….txt`: enough to find it, without the user's folder names. */
function shortPath(path: string): string {
  const sep = path.includes('\\') ? '\\' : '/'
  const parts = path.split(/[\\/]/).filter(Boolean)
  return `…${sep}${parts.slice(-2).join(sep)}`
}

/** A color picker that saves when you close it, not on every shade you drag through. */
function ColorPicker({ value, onCommit }: { value: string; onCommit: (c: string) => void }) {
  const [draft, setDraft] = useState(value)
  useEffect(() => setDraft(value), [value])
  return (
    <span className="color-field">
      {SUBTITLE_COLORS.map((c) => (
        <button
          key={c.v}
          type="button"
          className={`swatch${value.toUpperCase() === c.v ? ' on' : ''}`}
          style={{ background: c.v }}
          title={c.label}
          aria-label={c.label}
          aria-pressed={value.toUpperCase() === c.v}
          onClick={() => onCommit(c.v)}
        />
      ))}
      <input type="color" className="swatch-input" value={draft} aria-label="Custom subtitle color" onChange={(e) => setDraft(e.target.value)} onBlur={() => draft.toUpperCase() !== value.toUpperCase() && onCommit(draft.toUpperCase())} />
    </span>
  )
}

function SubtitlePreview({ s }: { s: Settings }) {
  const px = (22 * s.subtitleSizePercent) / 100
  const o = s.subtitleOutline
  const outline = o > 0 ? [`0 0 ${Math.max(1, o / 2)}px #000`, `0 0 ${Math.max(1, o / 2)}px #000`, `0 0 ${o}px #000`] : []
  const shadow = s.subtitleShadow > 0 ? [`${s.subtitleShadow}px ${s.subtitleShadow}px ${Math.max(1, s.subtitleShadow / 2)}px rgba(0,0,0,.9)`] : []
  return (
    <div className="sub-preview" aria-hidden>
      <span
        style={{
          fontSize: px,
          color: s.subtitleColor,
          fontFamily: s.subtitleFont ? `"${s.subtitleFont}", sans-serif` : undefined,
          textShadow: [...outline, ...shadow].join(', ') || undefined,
          background: s.subtitleBackground ? 'rgba(0,0,0,.6)' : undefined,
          marginBottom: `${(100 - s.subtitlePosition) * 0.9}px`,
        }}
      >
        Sample subtitle text
      </span>
    </div>
  )
}

function LangEditor({ value, onChange, label }: { value: string[]; onChange: (v: string[]) => void; label: string }) {
  const [draft, setDraft] = useState('')
  const add = () => {
    const code = draft.trim().toLowerCase()
    if (!code || value.includes(code)) return setDraft('')
    onChange([...value, code])
    setDraft('')
  }
  return (
    <div className="lang-editor">
      {value.length === 0 && <span className="faint" style={{ fontSize: 13 }}>None</span>}
      {value.map((l) => (
        <span key={l} className="chip accent">
          {langName(l)} <span className="mono" style={{ opacity: .7 }}>{l}</span>
          <button onClick={() => onChange(value.filter((x) => x !== l))} aria-label={`Remove ${l}`} style={{ display: 'grid' }}><Icon.X width={12} /></button>
        </span>
      ))}
      <input className="input" value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && add()} placeholder="en" maxLength={8} aria-label={`${label} language code`} />
      <button className="btn sm" onClick={add} disabled={!draft.trim()} aria-label={`Add ${label} language`}><Icon.Plus /></button>
    </div>
  )
}

/** Installs the app can't replace itself get told how to update instead of a button that would fail. */
function manualUpdateHint(kind: string | undefined): string {
  switch (kind) {
    case 'flatpak':
      return 'Update it with “flatpak update”.'
    case 'package':
      return 'Install the new .deb or .rpm from the release page, or update through your package manager.'
    case 'portable':
      return 'Download the new portable zip from the release page and replace the old folder. Your data folder is kept.'
    default:
      return 'Download the new version from the release page.'
  }
}

export function SettingsPage() {
  const { settings, save } = useSettings()
  // The open section lives in the address (#/settings?tab=audio), so it survives a reload and Back.
  const [params, setParams] = useSearchParams()
  const requested = params.get('tab')
  const tab: TabId = TABS.some((t) => t.id === requested) ? (requested as TabId) : 'general'
  const setTab = (id: TabId) => setParams(id === 'general' ? {} : { tab: id }, { replace: true })
  const toast = useToast()
  const network = useAsync(() => api.network(), [])
  const status = useAsync(() => api.status(), [])
  const engine = useAsync(() => api.engine(), [])
  const crashes = useAsync(() => api.crashReports(), [])
  const [host, setHost] = useState('')
  const displayHdr = useAsync(() => (tab === 'advanced' ? api.displayHdr().catch(() => null) : Promise.resolve(null)), [tab === 'advanced'])
  const videoChoices = useAsync(() => (tab === 'advanced' ? api.videoChoices().catch(() => null) : Promise.resolve(null)), [tab === 'advanced'])
  const compat = useAsync(() => api.compat().catch(() => []), [])
  const install = useAsync(() => api.installInfo().catch(() => null), [])
  // Asking the audio system for its devices starts a short-lived player, so only do it where the list is shown.
  const audioDevices = useAsync(() => (tab === 'audio' ? api.audioDevices().catch(() => []) : Promise.resolve([])), [tab === 'audio'])
  const [updateState, setUpdateState] = useState<'idle' | 'checking' | 'installing'>('idle')
  const [pendingUpdate, setPendingUpdate] = useState<Update | null>(null)
  const [updateProgress, setUpdateProgress] = useState<string | null>(null)
  const [reportOpen, setReportOpen] = useState(false)
  const [reportFile, setReportFile] = useState<string | null>(null)

  if (!settings) return <Loading />
  const hdrNote = hdrWarning(settings.videoHdrOutput, displayHdr.data)
  const hdrLine = hdrStatus(displayHdr.data)
  const update = async (patch: Partial<Settings>) => {
    try {
      await save({ ...settings, ...patch })
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save')
    }
  }
  const setHosts = async (hosts: string[]) => {
    try {
      network.setData(await api.setApprovedHosts(hosts))
      setHost('')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save')
    }
  }

  // Updates are signed; the app only installs one that matches the public key in its config.
  const checkForUpdates = async () => {
    setUpdateState('checking')
    try {
      const { check } = await import('@tauri-apps/plugin-updater')
      const found = await check()
      setPendingUpdate(found)
      if (!found) toast('ok', "You're on the latest version.")
    } catch (e) {
      const msg = e instanceof Error ? e.message : typeof e === 'string' ? e : 'unknown error'
      toast('error', `Couldn't check for updates: ${msg}`)
    } finally {
      setUpdateState('idle')
    }
  }
  const installUpdate = async () => {
    if (!pendingUpdate) return
    setUpdateState('installing')
    let total = 0
    let done = 0
    try {
      await pendingUpdate.downloadAndInstall((ev) => {
        if (ev.event === 'Started') total = ev.data.contentLength ?? 0
        else if (ev.event === 'Progress') {
          done += ev.data.chunkLength
          setUpdateProgress(total ? `${Math.min(100, Math.round((done / total) * 100))}%` : `${(done / 1_048_576).toFixed(1)} MB`)
        }
      })
      const { relaunch } = await import('@tauri-apps/plugin-process')
      await relaunch()
    } catch (e) {
      toast('error', `The update couldn't be installed: ${e instanceof Error ? e.message : String(e)}`)
      setUpdateState('idle')
      setUpdateProgress(null)
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Settings</h1>
          <p>Playback and appearance settings sync with your account when you sign in to sync. Hardware decoding and network approvals stay on this device.</p>
        </div>
      </div>
      <div className="settings">
        <div className="tabs" role="tablist" aria-label="Settings sections" onKeyDown={onTabKeys}>
          {TABS.map((t) => (
            <button key={t.id} role="tab" tabIndex={tab === t.id ? 0 : -1} aria-selected={tab === t.id} className={`tab${tab === t.id ? ' active' : ''}`} onClick={() => setTab(t.id)}>
              {t.label}
            </button>
          ))}
        </div>
        {tab === 'general' && (
          <>
        <div className="card set-group">
          <h2>Appearance</h2>
          <div className="set-row">
            <div className="label">Theme</div>
            <div className="ctl">
              <div className="seg">
                {(['dark', 'light', 'system'] as const).map((t) => (
                  <button key={t} className={settings.theme === t ? 'active' : ''} onClick={() => update({ theme: t })}>{t[0].toUpperCase() + t.slice(1)}</button>
                ))}
              </div>
            </div>
          </div>
        </div>

        <ProfilesSection />
          </>
        )}
        {tab === 'playback' && (
          <>
        <div className="card set-group">
          <h2>Playback</h2>
          <div className="set-row">
            <div>
              <div className="label">Preferred resolution</div>
              <div className="help">Sources closest to this rank first. Higher isn't automatically better: bigger files need more bandwidth.</div>
            </div>
            <div className="ctl">
              <div className="seg">
                {RESOLUTIONS.map((r) => (
                  <button key={r.label} className={settings.preferredResolution === r.v ? 'active' : ''} onClick={() => update({ preferredResolution: r.v })}>{r.label}</button>
                ))}
              </div>
            </div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Preferred codec</div>
              <div className="help">When sources offer a choice, this codec ranks higher. AV1 and HEVC are smaller for the same quality but need a newer GPU to decode smoothly.</div>
            </div>
            <div className="ctl">
              <div className="seg">
                {CODECS.map((c) => (
                  <button key={c.label} className={settings.preferredCodec === c.v ? 'active' : ''} onClick={() => update({ preferredCodec: c.v })}>{c.label}</button>
                ))}
              </div>
            </div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">HDR</div>
              <div className="help">{HDR_CHOICES.find((h) => h.v === settings.hdrPreference)?.help}</div>
            </div>
            <div className="ctl">
              <div className="seg">
                {HDR_CHOICES.map((h) => (
                  <button key={h.v} className={settings.hdrPreference === h.v ? 'active' : ''} onClick={() => update({ hdrPreference: h.v })}>{h.label}</button>
                ))}
              </div>
            </div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Highest bitrate (Mbit/s)</div>
              <div className="help">Sources that need more than this rank far down. It's estimated from file size and running time, so it applies when both are known.</div>
            </div>
            <div className="ctl">
              <div className="seg">
                {BITRATE_LIMITS.map((b) => (
                  <button key={b.label} className={settings.maxBitrateMbps === b.v ? 'active' : ''} onClick={() => update({ maxBitrateMbps: b.v })}>{b.label}</button>
                ))}
              </div>
            </div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Audio languages</div>
              <div className="help">Two-letter codes, most preferred first. Used for ranking sources and picking the audio track.</div>
            </div>
            <div className="ctl"><LangEditor label="audio" value={settings.audioLanguages} onChange={(v) => update({ audioLanguages: v })} /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Subtitle languages</div>
              <div className="help">Subtitles in these languages turn on automatically. Leave empty to keep them off.</div>
            </div>
            <div className="ctl"><LangEditor label="subtitle" value={settings.subtitleLanguages} onChange={(v) => update({ subtitleLanguages: v })} /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Quick play</div>
              <div className="help">“Play” starts the best-ranked source straight away. Turn off to always choose from the list.</div>
            </div>
            <div className="ctl"><input className="switch" type="checkbox" checked={settings.quickPlay} onChange={(e) => update({ quickPlay: e.target.checked })} aria-label="Quick play" /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Autoplay next episode</div>
              <div className="help">Near the end of an episode, show “Up next” and continue with the same source after a short countdown.</div>
            </div>
            <div className="ctl"><input className="switch" type="checkbox" checked={settings.autoplayNext} onChange={(e) => update({ autoplayNext: e.target.checked })} aria-label="Autoplay next episode" /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Count as watched at</div>
              <div className="help">How much of a title has to play before it is marked watched and leaves Continue watching. The default is 92%. At 100% only the very end counts.</div>
            </div>
            <div className="ctl"><RangeField label="Watched threshold" value={settings.watchedPercent} min={70} max={100} step={1} format={(n) => (n === 100 ? 'Only at the end' : `${n}%`)} onCommit={(n) => update({ watchedPercent: n })} /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Switch source automatically</div>
              <div className="help">If a source won't start, fails, or keeps stalling, Nimbus moves to the next best one and carries on from the same spot. Turn off to stay on the source you picked.</div>
            </div>
            <div className="ctl"><input className="switch" type="checkbox" checked={settings.autoSwitchSource} onChange={(e) => update({ autoSwitchSource: e.target.checked })} aria-label="Switch source automatically" /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Hardware decoding</div>
              <div className="help">Uses your GPU to decode video. Turn off if you see green frames or artifacts.</div>
            </div>
            <div className="ctl"><input className="switch" type="checkbox" checked={settings.hardwareDecoding} onChange={(e) => update({ hardwareDecoding: e.target.checked })} aria-label="Hardware decoding" /></div>
          </div>
        </div>

        <div className="card set-group">
          <h2>Torrents</h2>
          {status.data && !status.data.torrentAvailable ? (
            <div className="set-row">
              <div>
                <div className="label">Torrent streaming</div>
                <div className="help">This build doesn't include the torrent engine, so torrent sources are listed but can't be played.</div>
              </div>
            </div>
          ) : (
            <>
              <div className="set-row">
                <div>
                  <div className="label">Play torrent sources</div>
                  <div className="help">Streams torrents peer to peer. Other peers can see your IP address while one plays; use a VPN if that matters to you. Turn off to keep torrent sources unplayable.</div>
                </div>
                <div className="ctl"><input className="switch" type="checkbox" checked={settings.torrentEnabled} onChange={(e) => update({ torrentEnabled: e.target.checked })} aria-label="Play torrent sources" /></div>
              </div>
              {settings.torrentEnabled && (
                <div className="set-row">
                  <div>
                    <div className="label">Torrent speed</div>
                    <div className="help">{TORRENT_PROFILES.find((p) => p.v === settings.torrentProfile)?.help}</div>
                  </div>
                  <div className="ctl">
                    <div className="seg">
                      {TORRENT_PROFILES.map((p) => (
                        <button key={p.v} className={settings.torrentProfile === p.v ? 'active' : ''} onClick={() => update({ torrentProfile: p.v })}>{p.label}</button>
                      ))}
                    </div>
                  </div>
                </div>
              )}
            </>
          )}
        </div>
          </>
        )}
        {tab === 'subtitles' && (
          <>
        <div className="card set-group">
          <h2>Subtitles</h2>
          <div className="set-row">
            <div>
              <div className="label">Use subtitles from add-ons</div>
              <div className="help">Turn off to ignore every subtitle that add-ons offer (it also skips asking them, which makes the source list a little quicker). Subtitles inside the video file and ones you load yourself stay available.</div>
            </div>
            <div className="ctl"><input className="switch" type="checkbox" checked={settings.addonSubtitles} onChange={(e) => update({ addonSubtitles: e.target.checked })} aria-label="Use subtitles from add-ons" /></div>
          </div>
          <div className="set-row" style={{ alignItems: 'flex-start' }}>
            <div>
              <div className="label">Appearance</div>
              <div className="help">Applies to text subtitles, on this device, and to what's playing right now. Subtitles that carry their own styling (many .ass files) keep it.</div>
            </div>
            <div className="ctl"><SubtitlePreview s={settings} /></div>
          </div>
          <div className="set-row">
            <div className="label">Size</div>
            <div className="ctl"><RangeField label="Subtitle size" value={settings.subtitleSizePercent} min={50} max={200} step={5} format={(n) => `${n}%`} onCommit={(n) => update({ subtitleSizePercent: n })} /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Height</div>
              <div className="help">How far above the bottom edge they sit. Raise them if your screen crops the edges.</div>
            </div>
            <div className="ctl"><RangeField label="Subtitle height" value={100 - settings.subtitlePosition} min={0} max={40} format={(n) => (n === 0 ? 'Bottom' : `+${n}`)} onCommit={(n) => update({ subtitlePosition: 100 - n })} /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Font</div>
              <div className="help">If the font isn't installed on this device the player picks its own.</div>
            </div>
            <div className="ctl">
              <select className="input" value={settings.subtitleFont} onChange={(e) => update({ subtitleFont: e.target.value })} aria-label="Subtitle font">
                <option value="">Default</option>
                {settings.subtitleFont && !SUBTITLE_FONTS.includes(settings.subtitleFont) && <option value={settings.subtitleFont}>{settings.subtitleFont}</option>}
                {SUBTITLE_FONTS.map((f) => <option key={f} value={f}>{f}</option>)}
              </select>
            </div>
          </div>
          <div className="set-row">
            <div className="label">Color</div>
            <div className="ctl"><ColorPicker value={settings.subtitleColor} onCommit={(c) => update({ subtitleColor: c })} /></div>
          </div>
          <div className="set-row">
            <div className="label">Outline</div>
            <div className="ctl"><RangeField label="Subtitle outline" value={settings.subtitleOutline} min={0} max={10} format={(n) => (n === 0 ? 'None' : String(n))} onCommit={(n) => update({ subtitleOutline: n })} /></div>
          </div>
          <div className="set-row">
            <div className="label">Shadow</div>
            <div className="ctl"><RangeField label="Subtitle shadow" value={settings.subtitleShadow} min={0} max={10} format={(n) => (n === 0 ? 'None' : String(n))} onCommit={(n) => update({ subtitleShadow: n })} /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Background box</div>
              <div className="help">A dark box behind the text, for bright scenes.</div>
            </div>
            <div className="ctl"><input className="switch" type="checkbox" checked={settings.subtitleBackground} onChange={(e) => update({ subtitleBackground: e.target.checked })} aria-label="Subtitle background box" /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Remember delay for each language</div>
              <div className="help">When you nudge the subtitle delay, it's saved for that language and used the next time those subtitles show. Off by default: a delay that fixes one release is often wrong for the next.</div>
            </div>
            <div className="ctl"><input className="switch" type="checkbox" checked={settings.rememberSubtitleDelay} onChange={(e) => update({ rememberSubtitleDelay: e.target.checked })} aria-label="Remember subtitle delay for each language" /></div>
          </div>
          <div className="set-row">
            <div>
              <div className="label">Your own subtitle files</div>
              <div className="help">While something plays, open the audio and subtitles menu and choose “Add subtitle file…” (.srt, .ass, .ssa, .vtt or .sub). Text saved in other encodings is converted automatically.</div>
            </div>
          </div>
        </div>
          </>
        )}
        {tab === 'audio' && (
          <>
        <div className="card set-group">
          <h2>Audio</h2>
          <div className="set-row">
            <div>
              <div className="label">Output device</div>
              <div className="help">Where sound goes. “System default” follows whatever Windows is using. These audio settings stay on this device and apply to the next video (most also to what's playing).</div>
            </div>
            <div className="ctl">
              <select className="input" value={settings.audioDevice} onChange={(e) => update({ audioDevice: e.target.value })} aria-label="Audio output device">
                <option value="">System default</option>
                {settings.audioDevice && !(audioDevices.data ?? []).some((d) => d.name === settings.audioDevice) && <option value={settings.audioDevice}>Saved device (not found right now)</option>}
                {(audioDevices.data ?? []).map((d) => <option key={d.name} value={d.name}>{d.description}</option>)}
              </select>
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
                  <button key={a.v} className={settings.audioProcessing === a.v ? 'active' : ''} onClick={() => update({ audioProcessing: a.v })}>{a.label}</button>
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
        )}
        {tab === 'advanced' && (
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
                  <button key={v} className={settings.videoQuality === v ? 'active' : ''} onClick={() => update({ videoQuality: v })}>{l}</button>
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
                  <button key={n} className={settings.bufferCacheMib === n ? 'active' : ''} onClick={() => update({ bufferCacheMib: n })}>{n}</button>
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
                  <button key={n} className={settings.bufferResumeSecs === n ? 'active' : ''} onClick={() => update({ bufferResumeSecs: n })}>{n} s</button>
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
                  <button key={n} className={settings.networkTimeoutSecs === n ? 'active' : ''} onClick={() => update({ networkTimeoutSecs: n })}>{n} s</button>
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
                    <button onClick={() => api.forgetCompat(c.codec).then((left) => compat.setData(left))} aria-label={`Forget ${c.codec}`} style={{ display: 'grid' }}><Icon.X width={12} /></button>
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
        )}
        {tab === 'network' && (
          <>
        <SyncSection />

        <div className="card set-group">
          <h2>Network</h2>
          <div className="set-row" style={{ alignItems: 'flex-start' }}>
            <div>
              <div className="label">Allowed local hosts</div>
              <div className="help">Add-ons and sources on loopback or private addresses are blocked unless listed here. Cloud metadata addresses are always blocked.</div>
            </div>
            <form className="ctl" onSubmit={(e) => (e.preventDefault(), host.trim() && setHosts([...(network.data?.approvedHosts ?? []), host.trim()]))}>
              <input className="input" value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.20:8096" style={{ width: 200 }} aria-label="Host to allow" />
              <button className="btn" disabled={!host.trim()}><Icon.Plus /> Allow</button>
            </form>
          </div>
          <div className="hosts">
            {network.data?.approvedHosts.length === 0 && <span className="faint" style={{ fontSize: 13 }}>No local hosts allowed.</span>}
            {network.data?.approvedHosts.map((h) => (
              <div key={h} className="host">
                <Masked value={h} />
                <button className="icon-btn" onClick={() => setHosts(network.data!.approvedHosts.filter((x) => x !== h))} aria-label="Remove this host"><Icon.Trash /></button>
              </div>
            ))}
          </div>
        </div>
          </>
        )}
        {tab === 'about' && (
          <>
        <div className="card set-group">
          <h2>About</h2>
          <dl className="kv">
            <dt>Player engine</dt>
            <dd style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
              {engine.data && <i className={`dot${engine.data.available ? '' : ' off'}`} />}
              {engine.data?.detail ?? '…'}
            </dd>
            <dt>Version</dt><dd>{status.data?.version}</dd>
            <dt>Build</dt><dd>{__NIMBUS_BUILD__} · {__NIMBUS_CHANNEL__} · {__NIMBUS_COMMIT__}</dd>
            {inTauri && (
              <>
                <dt>Updates</dt>
                <dd style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
                  {pendingUpdate ? (
                    <>
                      <span>Version {pendingUpdate.version} is available.</span>
                      {install.data?.canSelfUpdate ? (
                        <button className="btn sm primary" onClick={installUpdate} disabled={updateState === 'installing'}>
                          {updateState === 'installing' ? `Installing${updateProgress ? ` ${updateProgress}` : '…'}` : 'Install and restart'}
                        </button>
                      ) : (
                        <span className="muted">{manualUpdateHint(install.data?.kind)}</span>
                      )}
                    </>
                  ) : (
                    <button className="btn sm" onClick={checkForUpdates} disabled={updateState !== 'idle'}>
                      {updateState === 'checking' ? 'Checking…' : 'Check for updates'}
                    </button>
                  )}
                  {updateState !== 'installing' && pendingUpdate && <button className="btn sm ghost" onClick={() => setPendingUpdate(null)}>Not now</button>}
                </dd>
              </>
            )}
            <dt>Data folder</dt><dd>{status.data ? <Masked value={status.data.dataDir} /> : '…'}</dd>
            <dt>Device ID</dt><dd>{status.data ? <Masked value={status.data.deviceId} /> : '…'}</dd>
            <dt>Crash reports</dt>
            <dd style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
              {crashes.data?.length ? (
                <>
                  {crashes.data.length} saved, latest {fmtDate(crashes.data[0].createdAt)}, {fmtClock(crashes.data[0].createdAt)}
                  <button
                    className="btn sm"
                    onClick={() => navigator.clipboard.writeText(crashes.data![0].text).then(() => toast('ok', 'Copied. Tokens and addresses are already removed.'), () => toast('error', 'Could not copy'))}
                  >
                    Copy latest
                  </button>
                  <button className="btn sm ghost" onClick={() => api.clearCrashReports().then(crashes.reload)}>Delete all</button>
                </>
              ) : (
                <span className="faint">None. Reports stay on this device and are never sent anywhere.</span>
              )}
            </dd>
            <dt>Diagnostics</dt>
            <dd style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
              <button className="btn sm" onClick={() => setReportOpen(true)}>Report a problem…</button>
              {reportFile ? (
                <>
                  {inTauri && (
                    <>
                      <button className="btn sm" onClick={() => api.openDiagnosticReport(false).catch((e) => toast('error', isAppError(e) ? e.message : 'Could not open it'))}>Open report</button>
                      <button className="btn sm ghost" onClick={() => api.openDiagnosticReport(true).catch((e) => toast('error', isAppError(e) ? e.message : 'Could not open the folder'))}>Show folder</button>
                    </>
                  )}
                  <span className="faint path-short" title="Saved in the app's data folder">{shortPath(reportFile)}</span>
                </>
              ) : (
                <span className="faint">System and graphics info, player stats, add-on health and recent logs, with tokens and private addresses removed. Nothing is sent anywhere.</span>
              )}
              {reportOpen && <ReportDialog onClose={() => setReportOpen(false)} onSaved={setReportFile} />}
            </dd>

          </dl>
        </div>
          </>
        )}
      </div>
    </>
  )
}
