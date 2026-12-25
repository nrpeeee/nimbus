import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../services/api', () => ({ api: { seek: vi.fn(), seekBy: vi.fn(), pause: vi.fn(), resume: vi.fn(), setVolume: vi.fn() }, inTauri: false }))
vi.mock('../../services/cast', () => ({ castService: { play: vi.fn(), pause: vi.fn(), seek: vi.fn(), setVolume: vi.fn() } }))
vi.mock('./cast', async (original) => ({ ...(await original<typeof import('./cast')>()), castNow: vi.fn(() => null) }))

import { api } from '../../services/api'
import type { PlayerSnapshot } from '../../services/types'
import { castService } from '../../services/cast'
import { castNow, type CastActive } from './cast'
import { changeVolume, isActive, skip, stateLabel, togglePause } from './controls'
import { choicesFor } from './QualityPicker'
import { statRows } from './panels'
import type { RankedStream } from '../../services/types'

const snap = (s: Record<string, unknown>) => s as unknown as PlayerSnapshot

beforeEach(() => vi.clearAllMocks())

describe('isActive', () => {
  it('is false without a snapshot', () => {
    expect(isActive(undefined)).toBe(false)
    expect(isActive(null)).toBe(false)
  })
  it('is true while something is loaded or playing', () => {
    for (const state of ['playing', 'paused', 'buffering', 'ready', 'resolving']) expect(isActive(snap({ state }))).toBe(true)
  })
  it('is false once stopped, finished or failed', () => {
    for (const state of ['idle', 'ended', 'failed']) expect(isActive(snap({ state }))).toBe(false)
  })
})

describe('while casting', () => {
  it('acts on the TV, from where the TV is', () => {
    const tv = { at: Date.now(), status: { playerState: 'PAUSED', currentTime: 60, duration: 100, volumeLevel: 0.98, isMuted: false } } as CastActive
    vi.mocked(castNow).mockReturnValue(tv)
    // This computer's player is paused behind the cast, and far behind the TV.
    const local = snap({ state: 'paused', positionMs: 5_000, durationMs: 100_000, volume: 40 })
    togglePause(local)
    skip(local, 10_000)
    changeVolume(local, 5)
    expect(castService.play).toHaveBeenCalled()
    expect(castService.seek).toHaveBeenCalledWith(70)
    expect(castService.setVolume).toHaveBeenCalledWith(1, false)
    expect(api.resume).not.toHaveBeenCalled()
    expect(api.seekBy).not.toHaveBeenCalled()
    vi.mocked(castNow).mockReturnValue(null)
  })
})

describe('stateLabel', () => {
  it('uses friendly names and passes unknown states through', () => {
    expect(stateLabel('playing')).toBe('Playing')
    expect(stateLabel('ended')).toBe('Finished')
    expect(stateLabel('resolving')).toBe('Opening')
    expect(stateLabel('weird')).toBe('weird')
  })
})

describe('skip', () => {
  it('hands this computer the distance, so the core can add up quick presses', () => {
    skip(snap({ state: 'playing', positionMs: 10_000, durationMs: 60_000 }), -10_000)
    expect(api.seekBy).toHaveBeenCalledWith(-10_000)
    expect(api.seek).not.toHaveBeenCalled()
  })
  it('counts a second press on the TV from where the first was headed', () => {
    const local = snap({ state: 'paused', positionMs: 0, durationMs: 100_000 })
    vi.mocked(castNow).mockReturnValue({ at: Date.now(), status: { playerState: 'PAUSED', currentTime: 95, duration: 100 } } as CastActive)
    skip(local, 10_000)
    expect(castService.seek).toHaveBeenLastCalledWith(99)
    vi.mocked(castNow).mockReturnValue({ at: Date.now(), status: { playerState: 'PAUSED', currentTime: 5, duration: 100 } } as CastActive)
    skip(local, -10_000)
    expect(castService.seek).toHaveBeenLastCalledWith(0)
    vi.mocked(castNow).mockReturnValue(null)
  })
})

describe('togglePause', () => {
  it('resumes when paused and pauses otherwise', () => {
    togglePause(snap({ state: 'paused' }))
    expect(api.resume).toHaveBeenCalledTimes(1)
    togglePause(snap({ state: 'playing' }))
    expect(api.pause).toHaveBeenCalledTimes(1)
  })
})

describe('swarm and cache metadata', () => {
  it('shows Instant and seeder counts in QualityPicker details', () => {
    const cached: RankedStream = {
      id: 'c1',
      playable: true,
      score: 100,
      reasons: [],
      stream: { providerId: 'p', providerName: 'Torrentio', source: { kind: 'url', url: 'https://x' }, headers: [], expires: false, subtitles: [] },
      quality: { resolution: '1080p', hdr: false, dolbyVision: false, languages: [], multiAudio: false, cacheStatus: 'cached', seeders: 0 },
    }
    const torrent: RankedStream = {
      id: 't1',
      playable: true,
      score: 80,
      reasons: [],
      stream: { providerId: 'p', providerName: 'Torrentio', source: { kind: 'torrent', infoHash: 'a'.repeat(40) }, headers: [], expires: false, subtitles: [] },
      quality: { resolution: '2160p', hdr: true, dolbyVision: false, languages: [], multiAudio: false, seeders: 142 },
    }
    const choices = choicesFor([cached, torrent], 'c1')
    expect(choices.find((c) => c.key === '1080p')?.detail).toContain('Instant')
    expect(choices.find((c) => c.key === '1080p')?.detail).not.toContain('seeders')
    expect(choices.find((c) => c.key === '2160p')?.detail).toContain('142 seeders')
  })

  it('includes active swarm peer counts in playback statRows', () => {
    const rows = statRows({}, snap({ state: 'playing', netBytesPerSec: 2_500_000, bufferedMs: 5_000, swarmPeers: 14, swarmSeenPeers: 60 }))
    expect(rows.find(([k]) => k === 'Swarm')?.[1]).toBe('14 connected (60 seen)')
  })
})
