import { describe, expect, it } from 'vitest'
import { hdrStatus, hdrWarning } from './hdr'

describe('hdrWarning', () => {
  it('says nothing when HDR output is off', () => {
    expect(hdrWarning(false, { supported: false, enabled: false })).toBeNull()
  })
  it('says nothing when Windows could not tell', () => {
    expect(hdrWarning(true, null)).toBeNull()
    expect(hdrWarning(true, undefined)).toBeNull()
  })
  it('says nothing when the display is ready', () => {
    expect(hdrWarning(true, { supported: true, enabled: true })).toBeNull()
  })
  it('points at the Windows switch when the display can do HDR but it is off', () => {
    expect(hdrWarning(true, { supported: true, enabled: false })).toContain('Settings → System → Display → HDR')
  })
  it('says the display cannot do HDR when it does not support it', () => {
    expect(hdrWarning(true, { supported: false, enabled: false })).toContain("can't show HDR")
  })
})

describe('hdrStatus', () => {
  it('says nothing while the check is still running', () => {
    expect(hdrStatus(undefined)).toBeNull()
  })
  it('admits when Windows gave no answer', () => {
    expect(hdrStatus(null)).toContain("Couldn't read")
  })
  it('reports unsupported, off and on', () => {
    expect(hdrStatus({ supported: false, enabled: false })).toContain("doesn't support HDR")
    expect(hdrStatus({ supported: true, enabled: false })).toContain('HDR is off')
    expect(hdrStatus({ supported: true, enabled: true })).toContain('HDR is on')
  })
})
