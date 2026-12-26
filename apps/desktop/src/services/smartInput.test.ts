import { describe, expect, it } from 'vitest'
import { detectInput, formatBytes, parseMagnet } from './smartInput'

const HASH = 'c12fe1c06bba254a9dc9f519b335aa7c1367a88a'
describe('detectInput', () => {
  it('reads magnets', () => {
    const m = detectInput(`magnet:?xt=urn:btih:${HASH.toUpperCase()}&dn=Some.Movie.2020.2160p.HDR.x265&tr=udp%3A%2F%2Fa&tr=udp%3A%2F%2Fb&xl=2147483648`)
    expect(m).toMatchObject({ kind: 'magnet', name: 'Some Movie 2020 2160p HDR x265', hash: HASH, trackers: 2, size: 2147483648 })
    expect((m as { quality: string[] }).quality).toEqual(['4K', 'HDR', 'HEVC'])
  })
  it('rejects a magnet without a valid hash', () => {
    expect(parseMagnet('magnet:?xt=urn:btih:nope')).toBeNull()
    expect(detectInput('magnet:?dn=x').kind).toBe('text')
  })
  it('reads stream URLs, manifests and plain text', () => {
    expect(detectInput('https://cdn.example.com/v/My_Show.S01E02.1080p.mkv?token=1')).toMatchObject({ kind: 'stream', host: 'cdn.example.com', ext: 'mkv', secure: true, file: expect.any(String) })
    expect(detectInput('https://addon.example.com/manifest.json').kind).toBe('addon')
    expect(detectInput('stremio://torrentio.strem.fun/providers=yts,eztv|sort=qualitysize/manifest.json')).toMatchObject({
      kind: 'addon',
      host: 'torrentio.strem.fun',
    })
    expect(detectInput('https://example.com/live/index.m3u8')).toMatchObject({ kind: 'stream', ext: 'm3u8' })
    expect(detectInput('dune part two')).toEqual({ kind: 'text', text: 'dune part two' })
    expect(detectInput('  ').kind).toBe('empty')
  })
  it('reads slash commands', () => {
    expect(detectInput('/Search the matrix')).toEqual({ kind: 'slash', name: 'search', arg: 'the matrix' })
    expect(detectInput('/')).toEqual({ kind: 'slash', name: '', arg: '' })
  })
  it('formats sizes', () => {
    expect(formatBytes(2147483648)).toBe('2.0 GB')
    expect(formatBytes(512)).toBe('512 B')
  })
})
