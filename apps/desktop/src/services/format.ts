/** Dates and times are shown in US English with a 12-hour clock ("Nov 5, 2026", "9:41 PM"), whatever locale Windows reports. */
export const LOCALE = 'en-US'

/** "Nov 5, 2026" (or "Nov 5" with `withYear: false`). */
export function fmtDate(value: string | number | Date, withYear = true): string {
  const d = new Date(value)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleDateString(LOCALE, withYear ? { year: 'numeric', month: 'short', day: 'numeric' } : { month: 'short', day: 'numeric' })
}

/** "9:41 PM". */
export function fmtClock(value: string | number | Date): string {
  const d = new Date(value)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleTimeString(LOCALE, { hour: 'numeric', minute: '2-digit', hour12: true })
}

export function fmtTime(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) ms = 0
  const s = Math.floor(ms / 1000)
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = s % 60
  const mm = h > 0 ? String(m).padStart(2, '0') : String(m)
  return `${h > 0 ? `${h}:` : ''}${mm}:${String(sec).padStart(2, '0')}`
}

export function fmtSize(bytes?: number | null): string | null {
  if (!bytes || bytes <= 0) return null
  const gb = bytes / 1024 ** 3
  if (gb >= 1) return `${gb.toFixed(gb >= 10 ? 0 : 1)} GB`
  return `${Math.round(bytes / 1024 ** 2)} MB`
}

export function pct(pos: number, dur: number): number {
  if (!dur || dur <= 0) return 0
  return Math.min(100, Math.max(0, (pos / dur) * 100))
}

export function episodeLabel(season?: number | null, episode?: number | null): string | null {
  if (season == null || episode == null) return null
  return `S${season}:E${episode}`
}

/** Route for a title's details page. */
export function titleHref(mediaType: string, id: string, providerId?: string | null): string {
  const q = providerId ? `?provider=${encodeURIComponent(providerId)}` : ''
  return `/title/${encodeURIComponent(mediaType)}/${encodeURIComponent(id)}${q}`
}

const LANGS: Record<string, string> = {
  en: 'English', eng: 'English', es: 'Spanish', spa: 'Spanish', fr: 'French', fre: 'French', fra: 'French',
  de: 'German', ger: 'German', deu: 'German', it: 'Italian', ita: 'Italian', pt: 'Portuguese', por: 'Portuguese',
  ru: 'Russian', rus: 'Russian', ja: 'Japanese', jpn: 'Japanese', ko: 'Korean', kor: 'Korean', hi: 'Hindi', hin: 'Hindi',
  zh: 'Chinese', chi: 'Chinese', zho: 'Chinese', ar: 'Arabic', ara: 'Arabic', nl: 'Dutch', dut: 'Dutch', und: 'Unknown',
}

export function langName(code?: string | null): string {
  if (!code) return 'Unknown'
  const lower = code.toLowerCase()
  return LANGS[lower] ?? LANGS[lower.split(/[-_]/)[0] ?? ''] ?? code.toUpperCase()
}

export function resolutionLabel(r?: string | null): string | null {
  if (!r) return null
  return r === '2160p' ? '4K' : r
}

const TYPE_LABELS: Record<string, [string, string]> = {
  movie: ['Movie', 'Movies'],
  series: ['Series', 'Series'],
  episode: ['Episode', 'Episodes'],
  channel: ['Channel', 'Channels'],
  tv: ['Live TV', 'Live TV'],
}

/** "Movie"/"Movies", "Live TV", … for a media type. */
export function typeLabel(t: string, plural = false): string {
  const l = TYPE_LABELS[t]
  return l ? l[plural ? 1 : 0] : t
}

/** "S2 · E4 · The Lighthouse" for an episode, from the title's episode list. */
export function episodeLine(v: { season?: number | null; episode?: number | null; title?: string | null } | undefined): string | null {
  if (!v) return null
  const se = [v.season != null ? `S${v.season}` : null, v.episode != null ? `E${v.episode}` : null].filter(Boolean).join(' · ')
  const title = v.title?.trim()
  // Skip a title that only repeats the number ("Episode 4").
  const named = title && !/^episode\s*\d+$/i.test(title) ? title : null
  return [se || null, named].filter(Boolean).join(' · ') || null
}

/** "3 days ago", "in 2 days", "just now": how long ago a date was, in words. */
export function timeAgo(value: string | number | Date, now = Date.now()): string {
  const t = new Date(value).getTime()
  if (!Number.isFinite(t)) return ''
  const diff = now - t
  const abs = Math.abs(diff)
  const units: [number, string][] = [[365 * 86400_000, 'year'], [30 * 86400_000, 'month'], [7 * 86400_000, 'week'], [86400_000, 'day'], [3600_000, 'hour'], [60_000, 'minute']]
  for (const [ms, name] of units) {
    if (abs >= ms) {
      const n = Math.floor(abs / ms)
      const word = `${n} ${name}${n > 1 ? 's' : ''}`
      return diff >= 0 ? `${word} ago` : `in ${word}`
    }
  }
  return 'just now'
}
