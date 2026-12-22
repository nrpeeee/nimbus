import { describe, expect, it, vi } from 'vitest'

vi.mock('../../services/api', () => ({
  api: { castTarget: vi.fn(async () => ({ url: 'https://cdn.example/a.mp4' })), playerState: vi.fn(), pause: vi.fn(async () => {}) },
  inTauri: false,
}))
vi.mock('../../services/cast', () => ({ castService: { loadMedia: vi.fn(async () => {}), stop: vi.fn(async () => {}) }, castErrorMessage: String }))

import { api } from '../../services/api'
import { castService, type CastDevice, type CastStatus } from '../../services/cast'
import type { NowPlayingInfo, PlayerView } from '../../services/types'
import { castNow, castPosition, castTo, playOnTv } from './cast'

const status = (s: Partial<CastStatus>) => ({ playerState: 'PLAYING', currentTime: 100, duration: 200, ...s }) as CastStatus

describe('castPosition', () => {
  it('moves on from the last report while playing, up to the end', () => {
    expect(castPosition({ status: status({}), at: 1000 }, 2500)).toBe(101.5)
    expect(castPosition({ status: status({}), at: 0 }, 500_000)).toBe(200)
  })
  it('stands still otherwise', () => {
    expect(castPosition({ status: status({ playerState: 'PAUSED' }), at: 0 }, 9000)).toBe(100)
    expect(castPosition({ status: null, at: 0 }, 9000)).toBe(0)
  })
})

describe('playOnTv', () => {
  it('sends the next video to the TV being cast to, and keeps this computer quiet', async () => {
    const np = { summary: { name: 'Show' } } as NowPlayingInfo
    vi.mocked(api.playerState).mockResolvedValue({ nowPlaying: np, snapshot: { tracks: [], positionMs: 0 } } as unknown as PlayerView)
    const play = vi.fn(async () => true)

    await playOnTv(play)
    expect(castService.loadMedia).not.toHaveBeenCalled()

    await castTo({ id: 'tv' } as CastDevice, np, 0)
    vi.mocked(api.pause).mockClear()
    await playOnTv(play)
    expect(castService.loadMedia).toHaveBeenCalledTimes(2)
    expect(api.pause).toHaveBeenCalled()
    expect(castNow()?.device.id).toBe('tv')

    vi.mocked(castService.loadMedia).mockRejectedValueOnce(new Error('no FFmpeg'))
    await expect(playOnTv(play)).rejects.toThrow('no FFmpeg')
    expect(castService.stop).toHaveBeenCalled()
    expect(castNow()).toBeNull()
  })
})
