import { describe, expect, it } from 'vitest'
import type { Chapter } from '../../services/types'
import { chapterAt } from './parts'
import { nextChapterMs, prevChapterMs } from './useHotkeys'

const sample: Chapter[] = [
  { title: 'Recap', startMs: 0, endMs: 30_000, kind: 'recap' },
  { title: 'Opening', startMs: 30_000, endMs: 120_000, kind: 'intro' },
  { title: 'Act 1', startMs: 120_000, endMs: 1_200_000, kind: 'normal' },
  { title: 'Credits', startMs: 1_200_000, endMs: 1_320_000, kind: 'credits' },
]

describe('chapter helpers', () => {
  it('finds the chapter covering a playhead position', () => {
    expect(chapterAt(sample, 0)?.kind).toBe('recap')
    expect(chapterAt(sample, 45_000)?.title).toBe('Opening')
    expect(chapterAt(sample, 120_000)?.kind).toBe('normal')
    expect(chapterAt(sample, 1_320_000)).toBeNull()
    expect(chapterAt([], 10_000)).toBeNull()
  })

  it('computes previous and next chapter jump targets', () => {
    expect(prevChapterMs(sample, 125_000)).toBe(120_000)
    expect(prevChapterMs(sample, 121_000)).toBe(30_000)
    expect(prevChapterMs(sample, 1_000)).toBe(0)
    expect(nextChapterMs(sample, 10_000)).toBe(30_000)
    expect(nextChapterMs(sample, 30_000)).toBe(120_000)
    expect(nextChapterMs(sample, 1_200_000)).toBeNull()
    expect(prevChapterMs([], 5_000)).toBeNull()
    expect(nextChapterMs([], 5_000)).toBeNull()
  })
})
