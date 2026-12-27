import { describe, expect, it } from 'vitest'
import { vaultPassphraseTooShort } from './types'

describe('vaultPassphraseTooShort', () => {
  it('asks for 12 characters only when making a vault', () => {
    expect(vaultPassphraseTooShort(true, 'elevenchars')).toBe(true)
    expect(vaultPassphraseTooShort(true, '  elevenchars  ')).toBe(true)
    expect(vaultPassphraseTooShort(true, 'twelve-chars')).toBe(false)
    expect(vaultPassphraseTooShort(false, 'short')).toBe(false)
  })
})
