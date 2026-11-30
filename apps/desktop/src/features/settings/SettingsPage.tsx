import { useEffect, useRef, useState, type ComponentType, type SVGProps } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { Settings } from '../../services/types'
import { useAsync, useSettings, useToast } from '../../app/state'
import { Loading } from '../../components/ui'
import * as Icon from '../../components/Icons'
import { setPreviews, useUserLists } from '../../services/userLists'
import { AddonsPage, ADDONS_ABOUT } from '../providers/AddonsPage'
import { ProfilesSection } from './ProfilesSection'
import { AboutTab } from './AboutTab'
import { AdvancedTab } from './AdvancedTab'
import { AudioTab } from './AudioTab'
import { NetworkTab } from './NetworkTab'
import { PlaybackTab } from './PlaybackTab'
import { SubtitlesTab } from './SubtitlesTab'
import { useUpdater } from './updater'
import { UI_SCALES, getUiScale, onUiScale, setUiScale } from '../../services/uiScale'

type Ico = ComponentType<SVGProps<SVGSVGElement>>

/** Every section of Settings and Add-ons in one index: icon, name, group, and what it covers. */
const SECTIONS: { id: string; label: string; icon: Ico; group: string; about: string }[] = [
  { id: 'addons', label: 'Add-ons', icon: Icon.Puzzle, group: 'Content', about: ADDONS_ABOUT },
  { id: 'general', label: 'General', icon: Icon.Window, group: 'Preferences', about: 'Appearance, interface size and who is watching.' },
  { id: 'previews', label: 'Previews', icon: Icon.Film, group: 'Preferences', about: 'How trailer previews behave on Home and title pages.' },
  { id: 'playback', label: 'Playback', icon: Icon.Play, group: 'Preferences', about: 'Quality, sources, autoplay and when a title counts as watched.' },
  { id: 'subtitles', label: 'Subtitles', icon: Icon.Captions, group: 'Preferences', about: 'Languages, size, colors and add-on subtitles.' },
  { id: 'audio', label: 'Audio', icon: Icon.Audio, group: 'Preferences', about: 'Languages, output device and leveling.' },
  { id: 'advanced', label: 'Advanced', icon: Icon.Layers, group: 'System', about: 'Decoder, renderer, HDR and buffering.' },
  { id: 'network', label: 'Sync & network', icon: Icon.Wifi, group: 'System', about: 'Your sync account, devices and approved local hosts.' },
  { id: 'about', label: 'About & help', icon: Icon.Help, group: 'System', about: 'Version, updates and problem reports.' },
]

function PreviewsSection() {
  const { previews } = useUserLists()
  return (
    <div className="card set-group">
      <h2>Trailer previews</h2>
      <div className="set-row">
        <div className="label-ico">
          <Icon.Play />
          <div>
            <div className="label" id="pv-autoplay">Default autoplay previews</div>
            <div className="help">Start a trailer on its own when a title is featured or opened. Off by default; the Trailer button always works. Applies when an add-on supplies a trailer.</div>
          </div>
        </div>
        <div className="ctl"><input className="switch" type="checkbox" aria-labelledby="pv-autoplay" checked={previews.autoplay} onChange={(e) => setPreviews({ autoplay: e.target.checked })} /></div>
      </div>
      <div className="set-row">
        <div className="label-ico">
          <Icon.VolumeX />
          <div>
            <div className="label" id="pv-muted">Start previews muted</div>
            <div className="help">Previews begin without sound; the speaker button turns it on.</div>
          </div>
        </div>
        <div className="ctl"><input className="switch" type="checkbox" aria-labelledby="pv-muted" checked={previews.muted} onChange={(e) => setPreviews({ muted: e.target.checked })} /></div>
      </div>
    </div>
  )
}

export function SettingsPage({ section }: { section?: 'addons' } = {}) {
  const { settings, save } = useSettings()
  // The open section lives in the address (#/settings?tab=audio, #/addons), so it survives a reload and Back.
  const [params] = useSearchParams()
  const nav = useNavigate()
  const requested = section ?? params.get('tab')
  const tab = SECTIONS.some((t) => t.id === requested) ? (requested as string) : 'general'
  const setTab = (id: string) => nav(id === 'addons' ? '/addons' : id === 'general' ? '/settings' : `/settings?tab=${id}`, { replace: true })
  const toast = useToast()
  const network = useAsync(() => api.network(), [])
  const status = useAsync(() => api.status(), [])
  const engine = useAsync(() => api.engine(), [])
  const crashes = useAsync(() => api.crashReports(), [])
  const [host, setHost] = useState('')
  const compat = useAsync(() => api.compat().catch(() => []), [])
  const install = useAsync(() => api.installInfo().catch(() => null), [])
  const updater = useUpdater()
  const [reportOpen, setReportOpen] = useState(false)
  const [reportFile, setReportFile] = useState<string | null>(null)
  const [uiScale, setScaleState] = useState(getUiScale)
  useEffect(() => {
    const off = onUiScale(setScaleState)
    return () => {
      off()
    }
  }, [])

  // The newest settings, so a change made while an earlier one is still saving builds on it instead of undoing it.
  const latestSettings = useRef(settings)
  latestSettings.current = settings

  if (!settings) return <Loading />
  const update = async (patch: Partial<Settings>) => {
    const base = latestSettings.current
    if (!base) return
    try {
      await save({ ...base, ...patch })
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save')
    }
  }

  const current = SECTIONS.find((x) => x.id === tab) ?? SECTIONS[1]!
  let lastGroup = ''
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Settings</h1>
          <p>Add-ons, preferences and system in one place. Preferences sync when you sign in; hardware and network choices stay on this device.</p>
        </div>
      </div>
      <div className="settings-layout">
        <nav className="settings-index" aria-label="Settings sections">
          {SECTIONS.map((x) => {
            const head = x.group !== lastGroup ? x.group : null
            lastGroup = x.group
            return (
              <div key={x.id} style={{ display: 'contents' }}>
                {head && <div className="index-group">{head}</div>}
                <button className={`index-row${tab === x.id ? ' active' : ''}`} aria-current={tab === x.id ? 'page' : undefined} onClick={() => setTab(x.id)}>
                  <x.icon />
                  <span>{x.label}</span>
                </button>
              </div>
            )
          })}
        </nav>
        <div className="settings">
          <div className="settings-section-head">
            <span className="ico"><current.icon /></span>
            <div>
              <h2>{current.label}</h2>
              <p>{current.about}</p>
            </div>
          </div>
          {tab === 'addons' && <AddonsPage />}
          {tab === 'previews' && <PreviewsSection />}
          {tab === 'general' && (
            <>
              <div className="card set-group">
                <h2>Appearance</h2>
                <div className="set-row">
                  <div className="label">Theme</div>
                  <div className="ctl">
                    <div className="seg">
                      {(['dark', 'light', 'system'] as const).map((t) => (
                        <button key={t} className={settings.theme === t ? 'active' : ''} aria-pressed={settings.theme === t} onClick={() => update({ theme: t })}>{t.charAt(0).toUpperCase() + t.slice(1)}</button>
                      ))}
                    </div>
                  </div>
                </div>
                <div className="set-row">
                  <div>
                    <div className="label" id="ui-scale-label">Interface size</div>
                    <div className="help">Makes text, controls and artwork bigger or smaller on this device. Ctrl + and Ctrl − do the same; Ctrl 0 resets.</div>
                  </div>
                  <div className="ctl">
                    <div className="seg" role="group" aria-labelledby="ui-scale-label">
                      {UI_SCALES.map((x) => (
                        <button key={x} className={uiScale === x ? 'active' : ''} aria-pressed={uiScale === x} onClick={() => setUiScale(x)}>
                          {Math.round(x * 100)}%
                        </button>
                      ))}
                    </div>
                  </div>
                </div>
              </div>

              <ProfilesSection />
            </>
          )}
          {tab === 'playback' && <PlaybackTab settings={settings} update={update} status={status} />}
          {tab === 'subtitles' && <SubtitlesTab settings={settings} update={update} />}
          {tab === 'audio' && <AudioTab settings={settings} update={update} />}
          {tab === 'advanced' && <AdvancedTab settings={settings} update={update} compat={compat} />}
          {tab === 'network' && <NetworkTab network={network} host={host} setHost={setHost} />}
          {tab === 'about' && <AboutTab status={status} engine={engine} crashes={crashes} install={install} updater={updater} report={{ reportOpen, setReportOpen, reportFile, setReportFile }} />}
        </div>
      </div>
    </>
  )
}
