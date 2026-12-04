import { describe, expect, it } from 'vitest'
import { episodeLabel, episodeLine, fmtRemaining, fmtSize, fmtTime, langName, pct, resolutionLabel, titleHref, typeLabel } from './format'

describe('fmtTime', () => {
  it('formats minutes and seconds', () => {
    expect(fmtTime(0)).toBe('0:00')
    expect(fmtTime(65_000)).toBe('1:05')
  })
  it('adds hours with padded minutes', () => {
    expect(fmtTime(3_600_000)).toBe('1:00:00')
    expect(fmtTime(3_723_000)).toBe('1:02:03')
  })
  it('treats negative and non-finite input as zero', () => {
    expect(fmtTime(-5)).toBe('0:00')
    expect(fmtTime(Number.NaN)).toBe('0:00')
  })
})

describe('fmtSize', () => {
  it('returns null for missing or empty sizes', () => {
    expect(fmtSize(undefined)).toBeNull()
    expect(fmtSize(null)).toBeNull()
    expect(fmtSize(0)).toBeNull()
  })
  it('uses MB below a gigabyte and GB above', () => {
    expect(fmtSize(5 * 1024 ** 2)).toBe('5 MB')
    expect(fmtSize(1.5 * 1024 ** 3)).toBe('1.5 GB')
    expect(fmtSize(20 * 1024 ** 3)).toBe('20 GB')
  })
})

describe('pct', () => {
  it('computes a percentage', () => expect(pct(50, 200)).toBe(25))
  it('is zero without a duration', () => expect(pct(50, 0)).toBe(0))
  it('clamps to 0..100', () => {
    expect(pct(300, 200)).toBe(100)
    expect(pct(-10, 200)).toBe(0)
  })
})

describe('episodeLabel', () => {
  it('labels season and episode, including specials (season 0)', () => {
    expect(episodeLabel(1, 2)).toBe('S1:E2')
    expect(episodeLabel(0, 5)).toBe('S0:E5')
  })
  it('is null when either part is missing', () => {
    expect(episodeLabel(null, 2)).toBeNull()
    expect(episodeLabel(1, undefined)).toBeNull()
  })
})

describe('titleHref', () => {
  it('builds a title route', () => expect(titleHref('movie', 'tt123')).toBe('/title/movie/tt123'))
  it('encodes ids and the provider', () => {
    expect(titleHref('series', 'tt1:2', 'my addon')).toBe('/title/series/tt1%3A2?provider=my%20addon')
  })
})

describe('langName', () => {
  it('maps common codes in any case', () => {
    expect(langName('en')).toBe('English')
    expect(langName('ENG')).toBe('English')
  })
  it('falls back to the upper-cased code, or Unknown', () => {
    expect(langName('xx')).toBe('XX')
    expect(langName(null)).toBe('Unknown')
  })
})

describe('resolutionLabel / typeLabel', () => {
  it('shows 2160p as 4K', () => {
    expect(resolutionLabel('2160p')).toBe('4K')
    expect(resolutionLabel('1080p')).toBe('1080p')
    expect(resolutionLabel(null)).toBeNull()
  })
  it('labels media types, singular and plural', () => {
    expect(typeLabel('movie')).toBe('Movie')
    expect(typeLabel('movie', true)).toBe('Movies')
    expect(typeLabel('tv')).toBe('Live TV')
    expect(typeLabel('weird')).toBe('weird')
  })
})

describe('episodeLine', () => {
  it('joins season, episode and a real title', () => expect(episodeLine({ season: 2, episode: 4, title: 'The Lighthouse' })).toBe('S2 · E4 · The Lighthouse'))
  it('drops a title that only repeats the number', () => expect(episodeLine({ season: 1, episode: 3, title: 'Episode 3' })).toBe('S1 · E3'))
  it('works with only a title, or nothing', () => {
    expect(episodeLine({ title: 'Pilot' })).toBe('Pilot')
    expect(episodeLine(undefined)).toBeNull()
    expect(episodeLine({})).toBeNull()
  })
})

describe('fmtRemaining', () => {
  it('rounds to minutes and never says 0', () => {
    expect(fmtRemaining(0, 23 * 60000)).toBe('23m left')
    expect(fmtRemaining(59_000, 60_000)).toBe('1m left')
    expect(fmtRemaining(10, 5)).toBe('1m left')
  })
  it('uses hours past an hour', () => {
    expect(fmtRemaining(0, 72 * 60000)).toBe('1h 12m left')
    expect(fmtRemaining(0, 120 * 60000)).toBe('2h left')
  })
})
