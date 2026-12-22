import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../services/api', () => ({ api: { seek: vi.fn(), pause: vi.fn(), resume: vi.fn(), setVolume: vi.fn() }, inTauri: false }))
vi.mock('../../services/cast', () => ({ castService: { play: vi.fn(), pause: vi.fn(), seek: vi.fn(), setVolume: vi.fn() } }))
vi.mock('./cast', async (original) => ({ ...(await original<typeof import('./cast')>()), castNow: vi.fn(() => null) }))

import { api } from '../../services/api'
import type { PlayerSnapshot } from '../../services/types'
import { castService } from '../../services/cast'
import { castNow, type CastActive } from './cast'
import { changeVolume, isActive, skip, stateLabel, togglePause } from './controls'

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
    expect(api.seek).not.toHaveBeenCalled()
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
  const at = (positionMs: number, durationMs: number) => snap({ state: 'playing', positionMs, durationMs })

  it('seeks forward and back by the delta', () => {
    skip(at(10_000, 60_000), 30_000)
    expect(api.seek).toHaveBeenLastCalledWith(40_000)
    skip(at(40_000, 60_000), -10_000)
    expect(api.seek).toHaveBeenLastCalledWith(30_000)
  })
  it('never goes before the start', () => {
    skip(at(5_000, 60_000), -30_000)
    expect(api.seek).toHaveBeenLastCalledWith(0)
  })
  it('stops one second short of the end', () => {
    skip(at(55_000, 60_000), 30_000)
    expect(api.seek).toHaveBeenLastCalledWith(59_000)
  })
  it('has no end limit when the duration is unknown', () => {
    skip(at(10_000, 0), 30_000)
    expect(api.seek).toHaveBeenLastCalledWith(40_000)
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
