/** What the command palette's box holds: plain text, a "/command", or something pasted that can be streamed or installed. */
export type SmartInput =
  | { kind: 'empty' }
  | { kind: 'text'; text: string }
  | { kind: 'slash'; name: string; arg: string }
  | { kind: 'magnet'; raw: string; name: string | null; hash: string | null; trackers: number; size: number | null; quality: string[] }
  | { kind: 'stream'; raw: string; host: string; file: string | null; ext: string | null; secure: boolean; quality: string[] }
  | { kind: 'addon'; raw: string; host: string }

const VIDEO_EXT = /\.(mp4|mkv|webm|avi|mov|m4v|ts|m3u8|mpd|flv|wmv)(?=$|[?#])/i
const QUALITY: [RegExp, string][] = [
  [/\b(2160p|4k|uhd)\b/i, '4K'], [/\b1080p\b/i, '1080p'], [/\b720p\b/i, '720p'], [/\b480p\b/i, '480p'],
  [/\b(hdr10\+?|hdr|dolby[ .-]?vision|dv)\b/i, 'HDR'], [/\b(x265|hevc|h\.?265)\b/i, 'HEVC'], [/\b(x264|h\.?264|avc)\b/i, 'H.264'],
  [/\b(remux)\b/i, 'Remux'], [/\b(web-?dl|webrip)\b/i, 'WEB'], [/\b(blu-?ray|bdrip)\b/i, 'BluRay'],
]
export const qualityTags = (name: string): string[] => QUALITY.filter(([re]) => re.test(name)).map(([, t]) => t)

/** Turns "Some.Movie.2020.1080p.WEB-DL" style names into something readable. */
export const prettyName = (raw: string): string => {
  let s = raw
  try { s = decodeURIComponent(raw) } catch { /* keep as is */ }
  return s.replace(VIDEO_EXT, '').replace(/[._]+/g, ' ').replace(/\s+/g, ' ').trim()
}

export const SLASH_COMMANDS: { name: string; hint: string; keywords?: string }[] = [
  { name: 'home', hint: 'Discover', keywords: 'discover' },
  { name: 'movies', hint: 'Browse movies' },
  { name: 'series', hint: 'Browse TV shows', keywords: 'tv shows' },
  { name: 'library', hint: 'Your saved titles' },
  { name: 'watching', hint: 'Continue watching' },
  { name: 'resume', hint: 'Pick up where you left off', keywords: 'continue' },
  { name: 'addons', hint: 'Manage extensions', keywords: 'plugins providers' },
  { name: 'settings', hint: 'Preferences' },
  { name: 'search', hint: 'Search all extensions: /search <title>' },
  { name: 'theme', hint: 'Toggle light / dark' },
  { name: 'profile', hint: 'Switch profile', keywords: 'user' },
]

export function parseMagnet(raw: string): Extract<SmartInput, { kind: 'magnet' }> | null {
  if (!/^magnet:\?/i.test(raw)) return null
  const q = new URLSearchParams(raw.slice(raw.indexOf('?') + 1))
  const xt = q.getAll('xt').find((v) => /^urn:btih:/i.test(v))
  if (!xt) return null
  const hash = xt.slice('urn:btih:'.length)
  if (!/^([a-f0-9]{40}|[a-z2-7]{32})$/i.test(hash)) return null
  const dn = q.get('dn')
  const xl = Number(q.get('xl'))
  return { kind: 'magnet', raw, name: dn ? prettyName(dn) : null, hash: hash.toLowerCase(), trackers: q.getAll('tr').length, size: Number.isFinite(xl) && xl > 0 ? xl : null, quality: dn ? qualityTags(dn) : [] }
}

export function detectInput(input: string): SmartInput {
  const v = input.trim()
  if (!v) return { kind: 'empty' }
  if (v.startsWith('/')) {
    const [head, ...rest] = v.slice(1).split(/\s+/)
    return { kind: 'slash', name: (head ?? '').toLowerCase(), arg: rest.join(' ') }
  }
  const magnet = parseMagnet(v)
  if (magnet) return magnet
  if (/^stremio:\/\/\S+$/i.test(v)) {
    try {
      const u = new URL(v.replace(/^stremio:\/\//i, 'https://'))
      if (u.host) return { kind: 'addon', raw: v, host: u.host }
    } catch { /* not a valid stremio URL */ }
  }
  if (/^https?:\/\/\S+$/i.test(v)) {
    let u: URL | null = null
    try { u = new URL(v) } catch { /* not a URL after all */ }
    if (u) {
      // A manifest address belongs to the add-on installer, not the player.
      if (/manifest\.json$/i.test(u.pathname) || /\/manifest\b/i.test(u.pathname)) return { kind: 'addon', raw: v, host: u.host }
      const last = u.pathname.split('/').filter(Boolean).pop() ?? null
      const ext = VIDEO_EXT.exec(u.pathname + u.search)?.[1]?.toLowerCase() ?? null
      if (ext || /\.json$/i.test(u.pathname) === false) {
        return { kind: 'stream', raw: v, host: u.host, file: last ? prettyName(last) : null, ext, secure: u.protocol === 'https:', quality: last ? qualityTags(last) : [] }
      }
      return { kind: 'addon', raw: v, host: u.host }
    }
  }
  return { kind: 'text', text: v }
}

export const formatBytes = (n: number): string => {
  const u = ['B', 'KB', 'MB', 'GB', 'TB']
  let i = 0
  let x = n
  while (x >= 1024 && i < u.length - 1) { x /= 1024; i++ }
  return `${x >= 10 || i === 0 ? Math.round(x) : x.toFixed(1)} ${u[i]}`
}
