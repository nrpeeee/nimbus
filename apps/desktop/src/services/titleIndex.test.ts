import { describe, expect, it } from 'vitest'
import { addTitles, findTitles, matchScore } from './titleIndex'

describe('matchScore', () => {
  it('ranks exact, then prefix, then word start, then inside a word, then letters in order', () => {
    const scores = [
      matchScore('Dune', 'dune'),
      matchScore('Dune: Part Two', 'dune'),
      matchScore('The Dune Saga', 'dune'),
      matchScore('Sandunes', 'dune'),
      matchScore('Dark Universe Network', 'dune'),
    ]
    expect(scores.every((s) => s > 0)).toBe(true)
    expect([...scores].sort((a, b) => b - a)).toEqual(scores)
  })
  it('ignores case and accents', () => {
    expect(matchScore('Amélie', 'amelie')).toBe(1000)
  })
  it('rejects text that does not contain the letters in order', () => {
    expect(matchScore('Northbound', 'xyz')).toBe(-1)
    expect(matchScore('Northbound', 'dn')).toBe(-1)
  })
  it('matches initials', () => {
    expect(matchScore('Breaking Bad', 'bb')).toBeGreaterThan(0)
  })
})

describe('title index', () => {
  it('finds remembered titles best match first, each once', () => {
    const t = (id: string, name: string) => ({ id, name, mediaType: 'movie' as const, genres: [], posterShape: 'poster' as const, providerId: 'p' })
    addTitles([t('1', 'The Long Horizon'), t('2', 'Horizon Line'), t('3', 'Low Tide')])
    addTitles([t('2', 'Horizon Line')])
    expect(findTitles('horizon').map((m) => m.id)).toEqual(['2', '1'])
    expect(findTitles('')).toEqual([])
  })
})
