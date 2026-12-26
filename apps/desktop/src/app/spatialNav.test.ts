import { describe, expect, it } from 'vitest'
import { NAV_TARGETS, isEditableTarget, pickNext, type Box } from './spatialNav'

const box = (left: number, top: number, w = 100, h = 150): Box => ({ left, top, right: left + w, bottom: top + h })
// Two rows of posters, 120 px apart horizontally, 200 px apart vertically; the second row is scrolled a little.
const row1 = [0, 120, 240, 360].map((x, i) => ({ box: box(x, 0), item: `a${i}` }))
const row2 = [40, 160, 280, 400].map((x, i) => ({ box: box(x, 200), item: `b${i}` }))
const all = [...row1, ...row2]
const from = (id: string) => all.find((c) => c.item === id)!.box
const others = (id: string) => all.filter((c) => c.item !== id)

describe('pickNext', () => {
  it('moves along a row', () => {
    expect(pickNext(from('a1'), others('a1'), 'right')).toBe('a2')
    expect(pickNext(from('a1'), others('a1'), 'left')).toBe('a0')
  })
  it('stops at the end of a row instead of wrapping to the next', () => {
    expect(pickNext(from('a3'), others('a3'), 'right')).toBeNull()
    expect(pickNext(from('a0'), others('a0'), 'left')).toBeNull()
  })
  it('goes down to the best-aligned item of the next row', () => {
    expect(pickNext(from('a2'), others('a2'), 'down')).toBe('b2')
    expect(pickNext(from('a3'), others('a3'), 'down')).toBe('b3')
  })
  it('goes up to the nearest row, not further', () => {
    const third = { box: box(160, 400), item: 'c0' }
    expect(pickNext(third.box, all, 'up')).toBe('b1')
  })
  it('reaches a wide button above a row (hero actions)', () => {
    const play = { box: box(0, -120, 110, 50), item: 'play' }
    const details = { box: box(130, -120, 130, 50), item: 'details' }
    expect(pickNext(from('a0'), [...others('a0'), play, details], 'up')).toBe('play')
    expect(pickNext(play.box, [details, ...all], 'right')).toBe('details')
    expect(pickNext(details.box, [play, ...all], 'down')).toBe('a1')
  })
  it('returns null with nothing in that direction', () => {
    expect(pickNext(from('b0'), others('b0'), 'down')).toBeNull()
  })
})

describe('spatialNav selectors and editable guard', () => {
  it('uses explicit [data-nav] instead of dead pre-Tailwind class selectors', () => {
    expect(NAV_TARGETS).toContain('[data-nav]')
    for (const legacy of ['.poster', '.cw-card', '.hero-actions', '.episode', '.genre-chips', '.load-more']) {
      expect(NAV_TARGETS).not.toContain(legacy)
    }
  })

  it('treats text inputs and sliders as editable, but allows checkbox switches in spatial nav', () => {
    const fakeEl = (opts: { matchNonInput?: boolean; inputType?: string | null }) =>
      ({
        closest: (sel: string) => {
          if (sel === 'input') {
            return opts.inputType !== undefined ? { getAttribute: () => opts.inputType } : null
          }
          return opts.matchNonInput ? {} : null
        },
      }) as unknown as Element

    expect(isEditableTarget(null)).toBe(false)
    expect(isEditableTarget(fakeEl({ matchNonInput: true }))).toBe(true)
    expect(isEditableTarget(fakeEl({ inputType: 'text' }))).toBe(true)
    expect(isEditableTarget(fakeEl({ inputType: 'password' }))).toBe(true)
    expect(isEditableTarget(fakeEl({ inputType: 'checkbox' }))).toBe(false)
    expect(isEditableTarget(fakeEl({ inputType: 'radio' }))).toBe(false)
  })
})
