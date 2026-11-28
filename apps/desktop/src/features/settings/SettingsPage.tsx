import { useEffect, useRef, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { Settings } from '../../services/types'
import { useAsync, useSettings, useToast } from '../../app/state'
import { Loading } from '../../components/ui'
import { onTabKeys } from '../../components/a11y'
import { ProfilesSection } from './ProfilesSection'
import { AboutTab } from './AboutTab'
import { AdvancedTab } from './AdvancedTab'
import { AudioTab } from './AudioTab'
import { NetworkTab } from './NetworkTab'
import { PlaybackTab } from './PlaybackTab'
import { SubtitlesTab } from './SubtitlesTab'
import { useUpdater } from './updater'
import { UI_SCALES, getUiScale, onUiScale, setUiScale } from '../../services/uiScale'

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
    </>
  )
}
