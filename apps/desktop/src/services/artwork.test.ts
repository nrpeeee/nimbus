import { describe, expect, it } from 'vitest'
import { pickTint } from './artwork'

/** RGBA bytes for `n` pixels of one color. */
const px = (rgb: [number, number, number], n: number) => Array.from({ length: n }, () => [...rgb, 255]).flat()
const hue = (tint: string | null) => Number(/hsl\((\d+)/.exec(tint ?? '')?.[1])

describe('pickTint', () => {
  it('finds the dominant hue and returns a deep, saturated wash', () => {
    const t = pickTint(px([30, 80, 200], 100))
    expect(hue(t)).toBeGreaterThan(215)
    expect(hue(t)).toBeLessThan(235)
    expect(t).toMatch(/ 45%\)$/)
  })
  it('prefers the strongest hue family over the plain average', () => {
    // mostly orange with a smaller patch of blue: the average would be a muddy gray-brown
    const t = pickTint([...px([230, 120, 20], 70), ...px([20, 60, 220], 30)])
    expect(hue(t)).toBeGreaterThan(20)
    expect(hue(t)).toBeLessThan(40)
  })
  it('ignores near-black, near-white and gray pixels', () => {
    const t = pickTint([...px([0, 0, 0], 300), ...px([255, 255, 255], 300), ...px([128, 128, 128], 300), ...px([200, 40, 40], 60)])
    expect(hue(t)).toBeLessThan(10)
  })
  it('returns null for an essentially colorless image', () => {
    expect(pickTint(px([120, 120, 125], 200))).toBeNull()
    expect(pickTint([])).toBeNull()
  })
  it('skips transparent pixels', () => {
    expect(pickTint(Array.from({ length: 50 }, () => [200, 20, 20, 0]).flat())).toBeNull()
  })
})
