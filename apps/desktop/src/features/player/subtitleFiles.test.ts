import { describe, expect, it } from 'vitest'
import { planSubtitleFiles } from './subtitleFiles'

const f = (name: string, size = 1000) => ({ name, size })

describe('planSubtitleFiles', () => {
  it('sends a single text file on its own', () => {
    expect(planSubtitleFiles([f('Movie.en.srt')])).toEqual({ kind: 'single', index: 0 })
  })
  it('pairs an .idx with the .sub of the same name, in either order and case', () => {
    expect(planSubtitleFiles([f('Movie.idx'), f('Movie.sub', 9_000_000)])).toEqual({ kind: 'vobsub', idx: 0, sub: 1 })
    expect(planSubtitleFiles([f('MOVIE.SUB', 9_000_000), f('movie.IDX')])).toEqual({ kind: 'vobsub', idx: 1, sub: 0 })
  })
  it('explains when only one of the pair was chosen', () => {
    expect(planSubtitleFiles([f('Movie.idx')])).toMatchObject({ kind: 'error' })
    expect(planSubtitleFiles([f('Movie.idx'), f('Other.sub')])).toMatchObject({ kind: 'error' })
  })
  it('keeps a lone .sub on the text path (MicroDVD), where the core decides', () => {
    expect(planSubtitleFiles([f('Movie.sub')])).toEqual({ kind: 'single', index: 0 })
  })
  it('refuses several unrelated files and nothing at all', () => {
    expect(planSubtitleFiles([f('a.srt'), f('b.srt')])).toMatchObject({ kind: 'error' })
    expect(planSubtitleFiles([])).toMatchObject({ kind: 'error' })
  })
  it('applies different size limits to text and VobSub files', () => {
    expect(planSubtitleFiles([f('a.srt', 6 * 1024 * 1024)])).toMatchObject({ kind: 'error' })
    expect(planSubtitleFiles([f('m.idx'), f('m.sub', 30 * 1024 * 1024)])).toMatchObject({ kind: 'vobsub' })
    expect(planSubtitleFiles([f('m.idx'), f('m.sub', 40 * 1024 * 1024)])).toMatchObject({ kind: 'error' })
    expect(planSubtitleFiles([f('m.idx', 2 * 1024 * 1024), f('m.sub')])).toMatchObject({ kind: 'error' })
  })
})
