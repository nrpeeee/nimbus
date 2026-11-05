import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../services/api', () => ({ api: { seek: vi.fn(), pause: vi.fn(), resume: vi.fn() } }))

import { api } from '../../services/api'
import type { PlayerSnapshot } from '../../services/types'
import { isActive, skip, stateLabel, togglePause } from './controls'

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
