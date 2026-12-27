export const TABS = [
  { id: 'general', label: 'General' },
  { id: 'system', label: 'System' },
  { id: 'profiles', label: 'Profiles' },
  { id: 'playback', label: 'Playback' },
  { id: 'quality', label: 'Quality' },
  { id: 'audio', label: 'Audio' },
  { id: 'subtitles', label: 'Subtitles' },
  { id: 'torrents', label: 'Torrents' },
  { id: 'devices', label: 'Devices & sync' },
  { id: 'advanced', label: 'Advanced' },
  { id: 'about', label: 'About' },
] as const
export type TabId = (typeof TABS)[number]['id']

/** The tabs on offer: System only exists on kiosk and Nimbus OS. */
export const tabsFor = (kiosk: boolean) => (kiosk ? TABS : TABS.filter((t) => t.id !== 'system'))

/** The tab an address asks for. Links from before the reorganization keep working. */
export function resolveTab(requested: string | null, kiosk: boolean): TabId {
  const wanted = requested === 'network' ? 'devices' : requested
  return tabsFor(kiosk).find((t) => t.id === wanted)?.id ?? 'general'
}
