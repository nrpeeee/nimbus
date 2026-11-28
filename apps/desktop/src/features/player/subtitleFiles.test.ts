import { describe, expect, it } from 'vitest'
import { packVobSub, planSubtitleFiles } from './subtitleFiles'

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

describe('packVobSub', () => {
  it('lays out four lengths, the two names, then the two files', async () => {
    const idx = new File(['IDX'], 'a.idx')
    const sub = new File([new Uint8Array([0, 0, 1, 0xba, 7])], 'a.sub')
    const out = await packVobSub(idx, sub)
    const v = new DataView(out.buffer, out.byteOffset, out.byteLength)
    expect([v.getUint32(0), v.getUint32(4), v.getUint32(8), v.getUint32(12)]).toEqual([5, 5, 3, 5])
    expect(out.length).toBe(16 + 5 + 5 + 3 + 5)
    expect(new TextDecoder().decode(out.slice(16, 21))).toBe('a.idx')
    expect(new TextDecoder().decode(out.slice(21, 26))).toBe('a.sub')
    expect(new TextDecoder().decode(out.slice(26, 29))).toBe('IDX')
    expect(Array.from(out.slice(29))).toEqual([0, 0, 1, 0xba, 7])
  })
})
