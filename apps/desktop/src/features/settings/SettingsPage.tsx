import { useEffect, useRef, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { isAppError } from '../../services/api'
import type { Settings } from '../../services/types'
import { useSettings, useToast } from '../../app/state'
import { useKiosk } from '../../app/kiosk'
import { ErrorNotice, Loading } from '../../components/ui'
import { onTabKeys } from '../../components/a11y'
import { ProfilesSection } from './ProfilesSection'
import { AboutTab } from './AboutTab'
import { AdvancedTab } from './AdvancedTab'
import { AudioTab } from './AudioTab'
import { NetworkTab } from './NetworkTab'
import { PlaybackTab } from './PlaybackTab'
import { QualityTab } from './QualityTab'
import { TorrentsTab } from './TorrentsTab'
import { resolveTab, tabsFor, type TabId } from './tabs'
import { SubtitlesTab } from './SubtitlesTab'
import { SystemTab } from './SystemTab'
import { useUpdater } from './updater'
import { UI_SCALES, getUiScale, onUiScale, setUiScale } from '../../services/uiScale'
import { PAGE_SUB, PAGE_TITLE, TAG_ACCENT } from '../../components/glass'
import { Switch } from '../../components/controls'
import { ON_OFF } from './choices'
import { Choice, Group, Row } from './rows'

const SCALE_OPTIONS = UI_SCALES.map((x) => ({ v: x, label: `${Math.round(x * 100)}%` }))

export function SettingsPage() {
  const { settings, error, reload, save } = useSettings()
  const kiosk = useKiosk()
  const tabs = tabsFor(kiosk.enabled)
  // The open section lives in the address (#/settings?tab=audio), so it survives a reload and Back.
  const [params, setParams] = useSearchParams()
  const tab = resolveTab(params.get('tab'), kiosk.enabled)
  const setTab = (id: TabId) => setParams(id === 'general' ? {} : { tab: id }, { replace: true })
  const toast = useToast()
  const [host, setHost] = useState('')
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

  if (!settings) return error ? <ErrorNotice error={error} onRetry={reload} /> : <Loading />
  const update = async (patch: Partial<Settings>) => {
    const base = latestSettings.current
    if (!base) return
    const next = { ...base, ...patch }
    latestSettings.current = next // a second change can arrive before the next render
    try {
      await save(next)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save')
    }
  }


  return (
    <div className="max-w-5xl space-y-5 pb-8">
      <header>
        <h1 className={PAGE_TITLE}>Settings</h1>
        <p className={`${PAGE_SUB} max-w-2xl`}>
          Playback and appearance follow your account when you sync. Hardware decoding and network approvals stay on this device.
        </p>
      </header>
      <div className="flex items-start gap-6">
      <div role="tablist" aria-label="Settings sections" aria-orientation="vertical" onKeyDown={onTabKeys} className="sticky top-0 flex w-40 flex-none flex-col gap-0.5">
        {tabs.map((t) => (
          <button
            key={t.id}
            id={`settings-tab-${t.id}`}
            role="tab"
            type="button"
            data-nav
            tabIndex={tab === t.id ? 0 : -1}
            aria-selected={tab === t.id}
            aria-controls="settings-panel"
            onClick={() => setTab(t.id)}
            className={`flex h-8 cursor-pointer items-center rounded-lg px-3 text-left text-[13px] font-medium transition-colors nimbus-focus ${tab === t.id ? 'bg-raised text-pearl' : 'text-muted hover:bg-white/[0.04] hover:text-pearl'}`}
          >
            {t.label}
          </button>
        ))}
      </div>
      <div id="settings-panel" role="tabpanel" aria-labelledby={`settings-tab-${tab}`} className="min-w-0 flex-1 space-y-4">
        {tab === 'general' && (
          <>
            <Group title="Appearance">
              <Row labelId="ui-scale-label" label="Interface size" help="Makes text, controls and artwork bigger or smaller on this device. Ctrl + and Ctrl − do the same; Ctrl 0 resets.">
                <Choice labelledBy="ui-scale-label" value={uiScale} options={SCALE_OPTIONS} onChange={setUiScale} />
              </Row>
              <Row label="High contrast" help="Brighter text, visible borders and a stronger focus outline on this device. It also turns on by itself when your system asks for more contrast.">
                <Switch checked={settings.highContrast} onChange={(v) => update({ highContrast: v })} label="High contrast" />
              </Row>
              <Row
                label="Appliance mode (Kiosk)"
                help={
                  kiosk.fromEnv
                    ? 'Enabled by the NIMBUS_KIOSK=1 environment variable for dedicated kiosk devices.'
                    : 'Preview Nimbus OS appliance mode: shows the Wi-Fi and battery status badge, hides window buttons, and adds the System settings tab.'
                }
              >
                {kiosk.fromEnv ? (
                  <span className={TAG_ACCENT}>Active (NIMBUS_KIOSK=1)</span>
                ) : (
                  <Switch checked={kiosk.previewEnabled} onChange={kiosk.setPreviewEnabled} label="Appliance mode preview" />
                )}
              </Row>
            </Group>
            <Group title="Discord">
              <Row label="Discord Rich Presence" help="Show what you're watching on your Discord profile.">
                <Choice label="Discord Rich Presence" value={settings.discordRichPresence} options={ON_OFF} onChange={(v) => update({ discordRichPresence: v })} />
              </Row>
            </Group>
          </>
        )}
        {tab === 'system' && kiosk.enabled && <SystemTab />}
        {tab === 'profiles' && <ProfilesSection />}
        {tab === 'playback' && <PlaybackTab settings={settings} update={update} />}
        {tab === 'quality' && <QualityTab settings={settings} update={update} />}
        {tab === 'audio' && <AudioTab settings={settings} update={update} />}
        {tab === 'subtitles' && <SubtitlesTab settings={settings} update={update} />}
        {tab === 'torrents' && <TorrentsTab settings={settings} update={update} />}
        {tab === 'devices' && <NetworkTab />}
        {tab === 'advanced' && <AdvancedTab settings={settings} update={update} host={host} setHost={setHost} />}
        {tab === 'about' && <AboutTab updater={updater} report={{ reportOpen, setReportOpen, reportFile, setReportFile }} />}
      </div>
      </div>
    </div>
  )
}
