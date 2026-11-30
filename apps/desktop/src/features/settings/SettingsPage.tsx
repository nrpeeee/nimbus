import { useEffect, useRef, useState, type ComponentType, type ReactNode, type SVGProps } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import type { Settings } from '../../services/types'
import { useAsync, useSettings, useToast } from '../../app/state'
import { useProfiles } from '../../app/profiles'
import { Loading } from '../../components/ui'
import { onTabKeys } from '../../components/a11y'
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

function PreviewsCard() {
  const { previews } = useUserLists()
  return (
    <div className="card set-group">
      <h2>Trailer previews</h2>
      <div className="set-row">
        <div>
          <div className="label" id="pv-autoplay">Default autoplay previews</div>
          <div className="help">Start a trailer on its own when a title is featured or opened. Off by default. Applies when an add-on supplies a trailer.</div>
        </div>
        <div className="ctl"><input className="switch" type="checkbox" aria-labelledby="pv-autoplay" checked={previews.autoplay} onChange={(e) => setPreviews({ autoplay: e.target.checked })} /></div>
      </div>
      <div className="set-row">
        <div>
          <div className="label" id="pv-muted">Start previews muted</div>
          <div className="help">Previews begin without sound; the speaker button on a hero turns it on.</div>
        </div>
        <div className="ctl"><input className="switch" type="checkbox" aria-labelledby="pv-muted" checked={previews.muted} onChange={(e) => setPreviews({ muted: e.target.checked })} /></div>
      </div>
    </div>
  )
}

/** The left column: who this is and what's in their library, from real data. */
function ProfileCard() {
  const { active } = useProfiles()
  const lists = useUserLists()
  const lib = useAsync(() => api.library().catch(() => null), [])
  const providers = useAsync(() => api.providers().catch(() => []), [])
  const sync = useAsync(() => api.syncStatus().catch(() => null), [])
  const done = lib.data?.history.filter((e) => e.progress.completed) ?? []
  const movies = done.filter((e) => e.summary.mediaType === 'movie').length
  const series = new Set(done.filter((e) => e.summary.mediaType === 'series').map((e) => e.summary.id)).size
  const stats: [string, ReactNode][] = [
    ['Collections', lists.collections.length],
    ['Saved titles', lib.data?.favorites.length ?? '–'],
    ['Watched movies', lib.data ? movies : '–'],
    ['Watched series', lib.data ? series : '–'],
    ['Active add-ons', providers.data ? providers.data.filter((p) => p.enabled).length : '–'],
  ]
  const name = active?.name ?? 'You'
  return (
    <aside className="card profile-card" aria-label="Profile">
      <span className="profile-avatar" style={{ background: active?.color ?? 'var(--accent)' }} aria-hidden="true">{name.charAt(0).toUpperCase()}</span>
      <div className="profile-name">{name}</div>
      <div className="profile-sub">{sync.data?.signedIn ? `Nimbus Sync · ${sync.data.accountName ?? 'signed in'}` : 'Nimbus · Local profile'}</div>
      <dl className="profile-stats">
        {stats.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
    </aside>
  )
}

/** One band of the dashboard: a heading with its description in the middle column, its cards in the right one. */
function Band({ id, icon: I, title, about, children }: { id: string; icon: Ico; title: string; about: string; children: ReactNode }) {
  return (
    <section className="set-band" id={id} aria-labelledby={`${id}-h`}>
      <div className="band-head">
        <h2 id={`${id}-h`}><I /> {title}</h2>
        <p>{about}</p>
      </div>
      <div className="band-body">{children}</div>
    </section>
  )
}

/** The pill tabs across the top: each opens one section. Old links (`?tab=advanced`, `?tab=backup`) land in the tab that holds them. */
const TABS: { id: string; label: string }[] = [
  { id: 'addons', label: 'Add-ons' },
  { id: 'general', label: 'General' },
  { id: 'previews', label: 'Previews' },
  { id: 'playback', label: 'Playback' },
  { id: 'subtitles', label: 'Subtitles' },
  { id: 'audio', label: 'Audio' },
  { id: 'network', label: 'Sync & Network' },
  { id: 'about', label: 'About & Help' },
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
          <p>Preferences sync when you sign in; hardware and network choices stay on this device.</p>
        </div>
      </div>
      <div className="settings-tabs" role="tablist" aria-label="Settings sections" onKeyDown={onTabKeys}>
        {TABS.map((t) => (
          <button key={t.id} role="tab" aria-selected={tab === t.id} tabIndex={tab === t.id ? 0 : -1} className={`settings-tab${tab === t.id ? ' active' : ''}`} onClick={() => setTab(t.id)}>
            {t.label}
          </button>
        ))}
      </div>
      <div className="settings-dash">
        <ProfileCard />
        <div className="settings-bands" role="tabpanel" aria-label={TABS.find((t) => t.id === tab)?.label}>
          {tab === 'addons' && (
            <>
              <Band id="set-addons" icon={Icon.Puzzle} title="Add-ons & catalogs" about={ADDONS_ABOUT}>
                <AddonsPage part="manage" />
              </Band>
              <Band id="set-backup" icon={Icon.Download} title="Backup & restore" about="Copy your add-on list to keep it safe or move it to another PC, and restore it from a backup.">
                <AddonsPage part="backup" />
              </Band>
            </>
          )}

          {tab === 'general' && (
            <Band id="set-general" icon={Icon.User} title="Account & profile" about="Appearance, interface size and who is watching on this device.">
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
            </Band>
          )}

          {tab === 'previews' && (
            <Band id="set-previews-band" icon={Icon.Film} title="Previews" about="How trailer previews behave on Home and title pages.">
              <PreviewsCard />
            </Band>
          )}

          {tab === 'playback' && (
            <>
              <Band id="set-playback" icon={Icon.Play} title="Playback & player" about="Quality, sources, autoplay and when a title counts as watched.">
                <PlaybackTab settings={settings} update={update} status={status} />
              </Band>
              <Band id="set-advanced" icon={Icon.Layers} title="Advanced" about="libmpv's decoder, renderer, HDR and buffering. The defaults suit most PCs.">
                <AdvancedTab settings={settings} update={update} compat={compat} />
              </Band>
            </>
          )}

          {tab === 'subtitles' && (
            <Band id="set-subtitles" icon={Icon.Captions} title="Subtitles" about="Languages, size, colors and add-on subtitles.">
              <SubtitlesTab settings={settings} update={update} />
            </Band>
          )}

          {tab === 'audio' && (
            <Band id="set-audio" icon={Icon.Audio} title="Audio" about="Languages, output device and leveling.">
              <AudioTab settings={settings} update={update} />
            </Band>
          )}

          {tab === 'network' && (
            <Band id="set-network" icon={Icon.Wifi} title="Sync & network" about="Your sync account and devices, and the local hosts you've approved.">
              <NetworkTab network={network} host={host} setHost={setHost} />
            </Band>
          )}

          {tab === 'about' && (
            <Band id="set-about" icon={Icon.Help} title="About & help" about="Version, updates, and reporting a problem.">
              <AboutTab status={status} engine={engine} crashes={crashes} install={install} updater={updater} report={{ reportOpen, setReportOpen, reportFile, setReportFile }} />
            </Band>
          )}
        </div>
      </div>
    </>
  )
}
