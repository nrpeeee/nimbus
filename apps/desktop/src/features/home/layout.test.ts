import { describe, expect, it } from 'vitest'
import { moveRow, pickFeatured } from './layout'

describe('moveRow', () => {
  it('swaps with a neighbor', () => {
    expect(moveRow(['a', 'b', 'c'], 'b', -1)).toEqual(['b', 'a', 'c'])
    expect(moveRow(['a', 'b', 'c'], 'b', 1)).toEqual(['a', 'c', 'b'])
  })
  it('does nothing at the ends or for an unknown key', () => {
    const k = ['a', 'b', 'c']
    expect(moveRow(k, 'a', -1)).toEqual(k)
    expect(moveRow(k, 'c', 1)).toEqual(k)
    expect(moveRow(k, 'zzz', 1)).toEqual(k)
  })
  it('does not mutate its input', () => {
    const k = ['a', 'b']
    moveRow(k, 'a', 1)
    expect(k).toEqual(['a', 'b'])
  })
})

describe('pickFeatured', () => {
  const t = (id: string) => ({ id, mediaType: 'movie' })
  it('takes the top of each row, then fills from the first row', () => {
    const rows = [{ items: [t('a'), t('b'), t('c')] }, { items: [t('x'), t('y')] }]
    expect(pickFeatured(rows, 4).map((x) => x.id)).toEqual(['a', 'x', 'b', 'c'])
  })
  it('never repeats a title and skips empty rows', () => {
    const rows = [{ items: [] }, { items: [t('a'), t('b')] }, { items: [t('a')] }]
    expect(pickFeatured(rows).map((x) => x.id)).toEqual(['a', 'b'])
  })
  it('stops at the limit', () => {
    const rows = [{ items: ['1', '2', '3', '4', '5', '6', '7'].map(t) }]
    expect(pickFeatured(rows, 5)).toHaveLength(5)
  })
})
