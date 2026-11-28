import { describe, expect, it } from 'vitest'
import { arrangeRows, moveRow, pickFeatured, rowKey } from './layout'

const row = (catalogId: string) => ({ providerId: 'p', mediaType: 'movie' as const, catalogId })
const keys = (rows: { catalogId: string }[]) => rows.map((r) => r.catalogId)

describe('rowKey', () => {
  it('joins provider, type and catalog', () => expect(rowKey(row('a'))).toBe('p/movie/a'))
})

describe('arrangeRows', () => {
  const rows = ['a', 'b', 'c', 'd'].map(row)

  it('keeps the usual order with no saved order', () => {
    expect(keys(arrangeRows(rows, [], []).all)).toEqual(['a', 'b', 'c', 'd'])
  })
  it('follows the saved order and puts unlisted rows after, in their usual order', () => {
    expect(keys(arrangeRows(rows, [rowKey(row('c'))], []).all)).toEqual(['c', 'a', 'b', 'd'])
  })
  it('splits off hidden rows', () => {
    const r = arrangeRows(rows, [rowKey(row('c')), rowKey(row('a'))], [rowKey(row('a'))])
    expect(keys(r.shown)).toEqual(['c', 'b', 'd'])
    expect(keys(r.hidden)).toEqual(['a'])
  })
  it('ignores saved keys for rows that no longer exist', () => {
    expect(keys(arrangeRows(rows, ['gone/movie/x', rowKey(row('b'))], []).all)).toEqual(['b', 'a', 'c', 'd'])
  })
})

describe('moveRow', () => {
  it('swaps with a neighbour', () => {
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
