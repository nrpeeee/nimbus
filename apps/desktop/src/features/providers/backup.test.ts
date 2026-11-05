import { describe, expect, it } from 'vitest'
import { BACKUP_FORMAT, buildBackup, parseBackup } from './backup'

const providers = [
  { manifestUrl: 'https://a.example/manifest.json', enabled: true },
  { manifestUrl: 'https://b.example/tok/manifest.json', enabled: false },
]

describe('buildBackup', () => {
  it('lists add-ons in order with their on/off state', () => {
    const parsed = JSON.parse(buildBackup(providers))
    expect(parsed.format).toBe(BACKUP_FORMAT)
    expect(parsed.addons).toEqual([
      { url: 'https://a.example/manifest.json', enabled: true },
      { url: 'https://b.example/tok/manifest.json', enabled: false },
    ])
  })
})

describe('parseBackup', () => {
  it('round-trips what buildBackup writes', () => {
    const r = parseBackup(buildBackup(providers))
    expect(r).toEqual({ ok: true, entries: [
      { url: 'https://a.example/manifest.json', enabled: true },
      { url: 'https://b.example/tok/manifest.json', enabled: false },
    ] })
  })
  it('accepts a plain list of links, one per line', () => {
    const r = parseBackup('https://a.example/manifest.json\r\n\r\n stremio://b.example/manifest.json \n')
    expect(r).toEqual({ ok: true, entries: [
      { url: 'https://a.example/manifest.json', enabled: true },
      { url: 'stremio://b.example/manifest.json', enabled: true },
    ] })
  })
  it('accepts a JSON array of links', () => {
    expect(parseBackup('["https://a.example/m.json"]')).toEqual({ ok: true, entries: [{ url: 'https://a.example/m.json', enabled: true }] })
  })
  it('drops duplicates and anything that is not a web or stremio link', () => {
    const r = parseBackup(JSON.stringify([
      'https://a.example/m.json', 'https://a.example/m.json', 'javascript:alert(1)', 'file:///etc/passwd', 'not a url', 42, null, { url: 'ftp://x/y' },
    ]))
    expect(r).toEqual({ ok: true, entries: [{ url: 'https://a.example/m.json', enabled: true }] })
  })
  it('only treats enabled: false as off', () => {
    const r = parseBackup(JSON.stringify({ format: BACKUP_FORMAT, addons: [{ url: 'https://a/x', enabled: false }, { url: 'https://b/x' }] }))
    expect(r).toEqual({ ok: true, entries: [{ url: 'https://a/x', enabled: false }, { url: 'https://b/x', enabled: true }] })
  })
  it('explains what is wrong', () => {
    expect(parseBackup('   ')).toEqual({ ok: false, error: 'Paste a backup first.' })
    expect(parseBackup('{"format":')).toMatchObject({ ok: false })
    expect(parseBackup('{"hello":1}')).toEqual({ ok: false, error: "That isn't a Nimbus add-on backup." })
    expect(parseBackup('["nope"]')).toEqual({ ok: false, error: 'No add-on links were found in that backup.' })
  })
  it('refuses an absurdly long list', () => {
    const many = Array.from({ length: 201 }, (_, i) => `https://h${i}.example/m.json`)
    expect(parseBackup(JSON.stringify(many))).toMatchObject({ ok: false })
  })
})
