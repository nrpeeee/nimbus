import { useEffect, useRef, useState, type ComponentType, type ReactNode, type SVGProps } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { Settings } from '../../services/types'
import { useAsync, useSettings, useToast } from '../../app/state'
import { useProfiles } from '../../app/profiles'
import { Loading } from '../../components/ui'
import { onTabKeys } from '../../components/a11y'
import * as Icon from '../../components/Icons'
import { AddonsPage } from '../providers/AddonsPage'
import { ProfilesSection } from './ProfilesSection'
import { AboutTab } from './AboutTab'
import { AdvancedTab } from './AdvancedTab'
import { AudioTab } from './AudioTab'
import { NetworkTab } from './NetworkTab'
import { PlaybackTab } from './PlaybackTab'
import { SubtitlesTab } from './SubtitlesTab'
import { useUpdater } from './updater'
import { AppearanceStudio } from './AppearanceStudio'

type Ico = ComponentType<SVGProps<SVGSVGElement>>

/** One section of the open tab: its title directly above its cards, in the wide column beside the profile card. */
function Band({ id, icon: I, title, children }: { id: string; icon: Ico; title: string; children: ReactNode }) {
  return (
    <section className="set-band" id={id} aria-labelledby={`${id}-h`}>
      <h2 className="band-title" id={`${id}-h`}><I /> {title}</h2>
      <div className="band-body">{children}</div>
    </section>
  )
}

/** The categories down the left of the studio: each opens one section. Old links (`?tab=advanced`, `?tab=backup`) land in the tab that holds them. */
const TABS: { id: string; label: string; icon: Ico }[] = [
  { id: 'general', label: 'General', icon: Icon.User },
  { id: 'playback', label: 'Playback', icon: Icon.Play },
  { id: 'subtitles', label: 'Subtitles', icon: Icon.Captions },
  { id: 'audio', label: 'Audio', icon: Icon.Audio },
  { id: 'addons', label: 'Add-ons', icon: Icon.Puzzle },
  { id: 'network', label: 'Sync & Network', icon: Icon.Wifi },
  { id: 'about', label: 'About & Help', icon: Icon.Help },
]
const ALIAS: Record<string, string> = { advanced: 'playback', backup: 'addons' }

export function SettingsPage({ section }: { section?: 'addons' } = {}) {
  const { settings, save } = useSettings()
  const [params] = useSearchParams()
  const nav = useNavigate()
  const requested = section ?? params.get('tab') ?? 'general'
  const tab = TABS.some((t) => t.id === (ALIAS[requested] ?? requested)) ? (ALIAS[requested] ?? requested) : 'general'
  const setTab = (id: string) => nav(id === 'addons' ? '/addons' : id === 'general' ? '/settings' : `/settings?tab=${id}`, { replace: true })
  const toast = useToast()
  const { openPicker } = useProfiles()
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

  // The newest settings, so a change made while an earlier one is still saving builds on it instead of undoing it.
  const latestSettings = useRef(settings)
  latestSettings.current = settings

  // An old link to a part of a tab (Advanced inside Playback, Backup inside Add-ons) scrolls to that part.
  const ready = !!settings
  useEffect(() => {
    if (!ready || !ALIAS[requested]) return
    const t = window.setTimeout(() => document.getElementById(`set-${requested}`)?.scrollIntoView({ block: 'start' }), 60)
    return () => window.clearTimeout(t)
  }, [ready, requested])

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
          <h1>Account & settings</h1>
        </div>
        <button className="btn" onClick={openPicker}>Switch profile</button>
      </div>
      <div className="grid gap-8 lg:grid-cols-[236px_minmax(0,1fr)] lg:gap-12">
        <nav aria-label="Settings categories" className="lg:sticky lg:top-[calc(var(--topbar-h)+16px)] lg:self-start">
          <div className="chips-scroll flex gap-1.5 overflow-x-auto lg:flex-col lg:overflow-visible" role="tablist" aria-orientation="vertical" aria-label="Settings sections" onKeyDown={(e) => onTabKeys(e, true)}>
            {TABS.map((t) => {
              const on = tab === t.id
              const I = t.icon
              return (
                <button
                  key={t.id}
                  role="tab"
                  aria-selected={on}
                  tabIndex={on ? 0 : -1}
                  onClick={() => setTab(t.id)}
                  className={`flex h-11 shrink-0 items-center gap-3 whitespace-nowrap rounded-xl px-3.5 text-left text-[13.5px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                    on ? 'bg-white/[0.09] font-semibold text-ink shadow-[inset_0_0_0_1px_rgba(255,255,255,0.09)]' : 'font-medium text-muted hover:bg-white/[0.06] hover:text-ink'
                  }`}
                >
                  <I className={`h-[18px] w-[18px] shrink-0 ${on ? 'text-accent' : 'text-faint'}`} aria-hidden="true" />
                  {t.label}
                </button>
              )
            })}
          </div>
        </nav>
        <div className="min-w-0">
        <div className="settings-bands" role="tabpanel" aria-label={TABS.find((t) => t.id === tab)?.label}>
          {tab === 'addons' && (
            <>
              <Band id="set-addons" icon={Icon.Puzzle} title="Add-ons & catalogs">
                <AddonsPage part="manage" />
              </Band>
              <Band id="set-backup" icon={Icon.Download} title="Backup & restore">
                <AddonsPage part="backup" />
              </Band>
            </>
          )}

          {tab === 'general' && (
            <Band id="set-general" icon={Icon.User} title="Account & profile">
              <div className="card set-group">
                <h2>Appearance</h2>
                <AppearanceStudio theme={settings.theme} onTheme={(t) => update({ theme: t })} />
              </div>
              <ProfilesSection />
            </Band>
          )}

          {tab === 'playback' && (
            <>
              <Band id="set-playback" icon={Icon.Play} title="Playback & player">
                <PlaybackTab settings={settings} update={update} status={status} />
              </Band>
              <Band id="set-advanced" icon={Icon.Layers} title="Advanced">
                <AdvancedTab settings={settings} update={update} compat={compat} />
              </Band>
            </>
          )}

          {tab === 'subtitles' && (
            <Band id="set-subtitles" icon={Icon.Captions} title="Subtitles">
              <SubtitlesTab settings={settings} update={update} />
            </Band>
          )}

          {tab === 'audio' && (
            <Band id="set-audio" icon={Icon.Audio} title="Audio">
              <AudioTab settings={settings} update={update} />
            </Band>
          )}

          {tab === 'network' && (
            <Band id="set-network" icon={Icon.Wifi} title="Sync & network">
              <NetworkTab network={network} host={host} setHost={setHost} />
            </Band>
          )}

          {tab === 'about' && (
            <Band id="set-about" icon={Icon.Help} title="About & help">
              <AboutTab status={status} engine={engine} crashes={crashes} install={install} updater={updater} report={{ reportOpen, setReportOpen, reportFile, setReportFile }} />
            </Band>
          )}
        </div>
        </div>
      </div>
    </>
  )
}
