import type { MediaSummary } from './types'

/**
 * How well `query` matches `text`, for ranking palette results; -1 when it does not match. Whole-text and word-start
 * matches beat matches inside a word, earlier beats later, and as a last resort the query's letters in order
 * ("bb" finds "Breaking Bad") still match, below any substring match. Case and accents are ignored.
 */
export function matchScore(text: string, query: string): number {
  const norm = (s: string) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase().trim()
  const t = norm(text)
  const q = norm(query)
  if (!q) return 0
  if (t === q) return 1000
  if (t.startsWith(q)) return 900 - Math.min(t.length - q.length, 100)
  const words = t.split(/[^a-z0-9]+/)
  if (words.some((w) => w.startsWith(q))) return 700 - t.indexOf(q)
  const i = t.indexOf(q)
  if (i >= 0) return 500 - Math.min(i, 100)
  // Letters in order: first letters of words count most ("tlh" for "The Long Horizon").
  let at = 0
  let score = 200
  for (const ch of q) {
    if (ch === ' ') continue
    const j = t.indexOf(ch, at)
    if (j < 0) return -1
    const wordStart = j === 0 || /[^a-z0-9]/.test(t[j - 1])
    score -= wordStart ? 0 : Math.min(j - at, 8)
    at = j + 1
  }
  return Math.max(1, score)
}

/**
 * Titles the app has shown this session (Home rows, Continue Watching, library, search results), so the command
 * palette can find them instantly without asking the add-ons.
 */
const titles = new Map<string, MediaSummary>()
const MAX = 2000

export function addTitles(items: MediaSummary[]) {
  for (const m of items) {
    const key = `${m.mediaType}/${m.id}`
    titles.delete(key) // re-insert, so the most recently seen titles survive the size cap
    titles.set(key, m)
  }
  while (titles.size > MAX) titles.delete(titles.keys().next().value!)
}

export function findTitles(query: string, limit = 6): MediaSummary[] {
  if (!query.trim()) return []
  return [...titles.values()]
    .map((m) => ({ m, s: matchScore(m.name, query) }))
    .filter((x) => x.s >= 0)
    .sort((a, b) => b.s - a.s)
    .slice(0, limit)
    .map((x) => x.m)
}
