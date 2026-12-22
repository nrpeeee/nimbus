import { describe, expect, it, vi } from 'vitest'

vi.mock('../../services/api', () => ({ api: {}, inTauri: false }))
vi.mock('../../services/cast', () => ({ castService: {}, castErrorMessage: String }))

import type { CastStatus } from '../../services/cast'
import { castPosition } from './cast'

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
