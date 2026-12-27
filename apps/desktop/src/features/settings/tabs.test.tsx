import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import type { Settings } from '../../services/types'
import { AdvancedTab } from './AdvancedTab'
import { AudioTab } from './AudioTab'
import { PlaybackTab } from './PlaybackTab'
import { QualityTab } from './QualityTab'
import { SubtitlesTab } from './SubtitlesTab'
import { resolveTab, tabsFor } from './tabs'
import { TorrentsTab } from './TorrentsTab'

vi.mock('../../app/state', () => ({
  useAsync: () => ({ data: null, loading: true, error: null, reload: () => {}, setData: () => {} }),
  useToast: () => () => {},
}))
vi.mock('../../app/kiosk', () => ({ useKiosk: () => ({ enabled: false, lock: null }) }))

describe('settings tab addresses', () => {
  it('keeps every old ?tab= link working', () => {
    for (const old of ['general', 'playback', 'subtitles', 'audio', 'advanced', 'about'] as const) {
      expect(resolveTab(old, false)).toBe(old)
    }
    expect(resolveTab('network', false)).toBe('devices')
    expect(resolveTab('system', true)).toBe('system')
  })

  it('falls back to General, including for System outside kiosk mode', () => {
    expect(resolveTab(null, false)).toBe('general')
    expect(resolveTab('nonsense', true)).toBe('general')
    expect(resolveTab('system', false)).toBe('general')
    expect(tabsFor(false).map((t) => t.id)).not.toContain('system')
  })
})

describe('where each setting lives', () => {
  const settings = {
    audioLanguages: [],
    subtitleLanguages: [],
    audioPassthrough: 'off',
    audioProcessing: 'off',
    audioDevice: '',
    subtitleColor: '#FFFFFF',
    subtitleFont: '',
    watchedPercent: 92,
    subtitleSizePercent: 100,
    subtitlePosition: 100,
    subtitleOutline: 0,
    subtitleShadow: 0,
    torrentEnabled: true,
    torrentProfile: 'standard',
    hdrPreference: 'any',
  } as unknown as Settings
  const props = { settings, update: async () => {} }
  const pages = {
    playback: renderToStaticMarkup(<PlaybackTab {...props} />),
    quality: renderToStaticMarkup(<QualityTab {...props} />),
    audio: renderToStaticMarkup(<AudioTab {...props} />),
    subtitles: renderToStaticMarkup(<SubtitlesTab {...props} />),
    torrents: renderToStaticMarkup(<TorrentsTab {...props} />),
    advanced: renderToStaticMarkup(<AdvancedTab {...props} host="" setHost={() => {}} />),
  }

  it.each(
    Object.entries({
      playback: ['Quick play', 'Autoplay next episode', 'Count as watched at', 'Switch source automatically'],
      quality: ['Preferred resolution', 'Preferred codec', 'HDR', 'Audio format', 'Highest bitrate (Mbit/s)', 'Picture quality', 'HDR on a normal screen', 'HDR output (experimental)', 'Clean up interlaced video'],
      audio: ['Output device', 'Audio languages'],
      subtitles: ['Subtitle languages', 'Use subtitles from extensions'],
      torrents: ['Play torrent sources', 'Torrent speed', 'Max torrent cache budget'],
      advanced: ['Hardware decoding', 'Hardware decoder', 'Renderer', 'Graphics API', 'Buffer size', 'Buffering defaults', 'Video defaults', 'Allowed local hosts', 'Playback statistics'],
    }),
  )('puts its settings on the %s tab and no other', (tab, labels) => {
    for (const label of labels) {
      const on = Object.entries(pages).filter(([, html]) => html.includes(`>${label}</h3>`))
      expect(on.map(([id]) => id), label).toEqual([tab])
      expect(Object.values(pages).join('').split(`>${label}</h3>`), label).toHaveLength(2)
    }
  })
})
